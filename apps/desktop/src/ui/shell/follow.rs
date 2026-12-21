use gpui_kit::{Context, Entity, Window};

use super::{ProfilePage, Shell};
use crate::backend::feed::FeedUnread;
use crate::backend::{Profile, Standing};
use crate::state::flow::Named;
use crate::state::profile::{self, Follow};
use crate::ui::look::Look;

pub(crate) fn button_of(profile: &Profile) -> Option<Follow> {
    profile::follow(
        profile.you_follow,
        profile.you_requested,
        profile.follows_you,
    )
}

impl Shell {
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
        let wanted = matches!(button, Follow::Follow | Follow::FollowBack);
        self.send_follow(&page, profile.named, wanted, window, cx);
    }

    fn follow_again(
        &mut self,
        page: &Entity<ProfilePage>,
        who: Named,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.reads_held_back() || page.read(cx).following_sent {
            return;
        }
        self.send_follow(page, who, true, window, cx);
    }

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
                let words = said(&who, was, &answer, &look);
                let undone = matches!(&answer, Ok(standing)
                    if standing.following != Some(true) && standing.requested != Some(true))
                    && matches!(was, Some(Follow::Following | Follow::Requested));
                let undo = undone.then(|| {
                    let page = page.clone();
                    let who = who.clone();
                    crate::ui::toast::Action {
                        label: look.tr("toast-undo").into(),
                        does: std::rc::Rc::new(move |shell: &mut Shell, window, cx| {
                            if let Some(page) = page.upgrade() {
                                shell.follow_again(&page, who.clone(), window, cx);
                            }
                        }),
                    }
                });
                shell.tell_with(words, undo, cx);
            })
            .ok();
        })
        .detach();
    }
}

fn stand(profile: &mut Profile, standing: Standing) {
    if let Some(following) = standing.following {
        profile.you_follow = Some(following);
    }
    if let Some(requested) = standing.requested {
        profile.you_requested = Some(requested);
    }
}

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
