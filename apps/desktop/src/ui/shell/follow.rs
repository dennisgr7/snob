//! The button by another account's names on its profile: follow, follow
//! back, and, once asked, unfollow or withdraw a request it has not
//! answered. **The person's press is the yes**: a follow goes at once; an
//! unfollow and a withdrawal ask first, since a private account must then
//! accept again. After the write the button says what Instagram answered,
//! with no read of its own. One press at a time on a profile.

use gpui_kit::{Context, Entity, FocusHandle, Window};

use super::{ProfilePage, Shell};
use crate::backend::feed::FeedUnread;
use crate::backend::{Profile, Standing};
use crate::state::flow::Named;
use crate::state::profile::{self, Follow};
use crate::ui::look::Look;

/// The question an unfollow or a withdrawal asks first.
pub(crate) struct FollowQuestion {
    pub who: Named,
    /// A request it has not answered is withdrawn, rather than a follow
    /// undone.
    pub withdraw: bool,
    /// Whether the account is private, which the question says.
    pub private: bool,
    pub focus: FocusHandle,
    /// The answer focus starts on: the one that sends nothing.
    pub cancel: FocusHandle,
    pub from: Option<FocusHandle>,
}

/// The button a profile shows by its names, from how the viewer stands
/// with it.
pub(crate) fn button_of(profile: &Profile) -> Option<Follow> {
    profile::follow(
        profile.you_follow,
        profile.you_requested,
        profile.follows_you,
    )
}

impl Shell {
    /// A press of the button by the profile's names: a follow is sent, an
    /// unfollow or a withdrawal asked first. Nothing while one is on its
    /// way, or while the band holds every read back.
    pub(crate) fn press_follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.profile_page() else {
            return;
        };
        if self.reads_held_back() {
            return;
        }
        let read = page.read(cx);
        if read.following_sent {
            return;
        }
        let Some(profile) = read.profile.clone() else {
            return;
        };
        let Some(button) = button_of(&profile) else {
            return;
        };
        match button {
            Follow::Follow | Follow::FollowBack => {
                self.send_follow(&page, profile.named, true, window, cx);
            }
            Follow::Following | Follow::Requested => {
                let from = window.focused(cx);
                let (focus, cancel) = (cx.focus_handle(), cx.focus_handle());
                window.focus(&cancel, cx);
                self.pages.unfollowing = Some(FollowQuestion {
                    who: profile.named,
                    withdraw: button == Follow::Requested,
                    private: profile.is_private,
                    focus,
                    cancel,
                    from,
                });
                cx.notify();
            }
        }
    }

    /// "Unfollow" or "Withdraw" in the question: it is sent, as the profile
    /// shown now acts as.
    pub(crate) fn unfollow_confirmed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asked) = self.pages.unfollowing.take() else {
            return;
        };
        if let Some(from) = &asked.from {
            window.focus(from, cx);
        }
        cx.notify();
        let Some(page) = self
            .profile_page()
            .filter(|page| page.read(cx).who.pk == asked.who.pk)
        else {
            return;
        };
        self.send_follow(&page, asked.who, false, window, cx);
    }

    /// "Cancel" in the question, or it closed: nothing is sent.
    pub(crate) fn keep_following(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(asked) = self.pages.unfollowing.take() {
            if let Some(from) = asked.from {
                window.focus(&from, cx);
            }
            cx.notify();
        }
    }

    /// Sends a follow of `who` when `wanted`, else its undo, as `page`'s
    /// account: the button says what the answer said once it comes.
    fn send_follow(
        &mut self,
        page: &Entity<ProfilePage>,
        who: Named,
        wanted: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (viewer, was) = page.update(cx, |page, cx| {
            page.following_sent = true;
            cx.notify();
            (page.viewer, page.profile.as_ref().and_then(button_of))
        });
        let sending = self.backend.follow(who.clone(), wanted, viewer);
        let page = page.downgrade();
        cx.spawn_in(window, async move |this, cx| {
            let answer = sending
                .await
                .unwrap_or_else(|_| Err(FeedUnread::Failed(String::new())));
            this.update(cx, |shell, cx| {
                let look = Look::now(cx).clone();
                page.update(cx, |page, cx| {
                    page.following_sent = false;
                    if let (Ok(standing), Some(profile)) = (&answer, page.profile.as_mut()) {
                        stand(profile, *standing);
                    }
                    cx.notify();
                })
                .ok();
                let said = said(&who, was, &answer, &look);
                shell.announce(said, cx);
            })
            .ok();
        })
        .detach();
    }
}

/// How the viewer stands with the account now, where the answer said.
fn stand(profile: &mut Profile, standing: Standing) {
    if let Some(following) = standing.following {
        profile.you_follow = Some(following);
    }
    if let Some(requested) = standing.requested {
        profile.you_requested = Some(requested);
    }
}

/// The quiet line a press ends with: what became of it, or why nothing
/// went.
fn said(
    who: &Named,
    was: Option<Follow>,
    answer: &Result<Standing, FeedUnread>,
    look: &Look,
) -> String {
    let account = crate::ui::screens::handle(who);
    let with = |key: &str| look.tr_with(key, &[("account", &account)]);
    match answer {
        Ok(standing) if standing.following == Some(true) => with("profile-followed"),
        Ok(standing) if standing.requested == Some(true) => with("profile-requested-now"),
        Ok(_) if was == Some(Follow::Requested) => with("profile-withdrawn"),
        Ok(_) => with("profile-unfollowed"),
        Err(FeedUnread::Later(at)) => look.tr_with(
            "profile-follow-later",
            &[("time", &crate::ui::screens::words::clock_words(*at, look))],
        ),
        Err(why @ (FeedUnread::Paused(_) | FeedUnread::NoSession)) => {
            super::unread_words(why, look)
        }
        Err(_) if matches!(was, Some(Follow::Follow | Follow::FollowBack)) => {
            look.tr("profile-follow-failed")
        }
        Err(_) => look.tr("profile-unfollow-failed"),
    }
}
