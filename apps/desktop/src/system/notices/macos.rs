//! Notifications on macOS: `UNUserNotificationCenter`, which shows them as
//! banners and keeps them in Notification Center.
//!
//! **No bar and no quiet change**: a notification there is its words, a
//! picture and its buttons, and one added again comes up again. So
//! something going on is told once, and its end takes its place.
//!
//! **Only from an app bundle**: the center raises an exception, which ends
//! the process, for a program that is not in one, as a build run from its
//! folder is. Then nothing is shown.
//!
//! **A copy of the picture is attached**: the system moves the file it is
//! handed into its own store, and the person's file stays where it is.
//!
//! The first notification asks the person, in the system's own dialog,
//! whether the app may show any.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{Bool, ProtocolObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_foundation::{
    NSArray, NSBundle, NSError, NSObject, NSObjectProtocol, NSSet, NSString, NSURL,
};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification, UNNotificationAction,
    UNNotificationActionOptions, UNNotificationAttachment, UNNotificationCategory,
    UNNotificationCategoryOptions, UNNotificationDefaultActionIdentifier,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationSound, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};

use super::{Answered, Identity, Shows, Toast};

/// A set of buttons as the system knows it: its identifier, and itself.
type Category = (String, Retained<UNNotificationCategory>);

pub(super) struct Center {
    center: Retained<UNUserNotificationCenter>,
    /// The center holds its delegate weakly: kept here, it hears presses
    /// for as long as the app runs.
    _delegate: Retained<Delegate>,
    /// Every set of buttons registered so far, by their words: the system
    /// replaces the whole set whenever one is added.
    categories: RefCell<HashMap<Vec<String>, Category>>,
    asked: Cell<bool>,
    /// What tells of something going on, taken away when the app goes.
    passing: RefCell<HashSet<String>>,
    kept: PathBuf,
}

impl Center {
    pub(super) fn new(identity: &Identity, answered: Answered) -> Option<Self> {
        if NSBundle::mainBundle().bundleIdentifier().is_none() {
            tracing::info!("not in an app bundle: no notifications");
            return None;
        }
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let delegate = Delegate::new(answered);
        center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        Some(Self {
            center,
            _delegate: delegate,
            categories: RefCell::new(HashMap::new()),
            asked: Cell::new(false),
            passing: RefCell::new(HashSet::new()),
            kept: identity.kept.clone(),
        })
    }

    pub(super) fn show(&self, toast: &Toast) {
        self.ask();
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&toast.title));
        content.setBody(&NSString::from_str(&toast.body));
        if !toast.buttons.is_empty() {
            let category = self.category(&toast.buttons);
            content.setCategoryIdentifier(&NSString::from_str(&category));
        }
        if let Some(attached) = toast
            .picture
            .as_ref()
            .and_then(|picture| self.attached(&picture.path))
        {
            content.setAttachments(&NSArray::from_retained_slice(&[attached]));
        }
        if toast.passing() {
            self.passing.borrow_mut().insert(toast.tag.clone());
        } else {
            self.passing.borrow_mut().remove(&toast.tag);
            content.setSound(Some(&UNNotificationSound::defaultSound()));
        }

        // No trigger is now, and the tag as the request's identifier has a
        // newer notification take the place of the one before.
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(&toast.tag),
            &content,
            None,
        );
        let done = RcBlock::new(|error: *mut NSError| {
            // SAFETY: when not null, `error` is an `NSError` that lives as
            // long as this call.
            if let Some(error) = unsafe { error.as_ref() } {
                tracing::warn!(error = %error.localizedDescription(), "a notification was not shown");
            }
        });
        self.center
            .addNotificationRequest_withCompletionHandler(&request, Some(&done));
    }

    /// Never asked: [`Shows::changes`] is false here.
    pub(super) fn change(&self, _: &Toast) {}

    pub(super) fn dismiss(&self, tag: &str) {
        self.passing.borrow_mut().remove(tag);
        self.remove(&[tag.to_string()]);
    }

    pub(super) fn shows(&self) -> Shows {
        Shows {
            progress: false,
            changes: false,
            pictures: true,
            buttons: true,
        }
    }

    fn remove(&self, tags: &[String]) {
        let tags: Vec<Retained<NSString>> =
            tags.iter().map(|tag| NSString::from_str(tag)).collect();
        let tags = NSArray::from_retained_slice(&tags);
        self.center
            .removePendingNotificationRequestsWithIdentifiers(&tags);
        self.center
            .removeDeliveredNotificationsWithIdentifiers(&tags);
    }

    fn ask(&self) {
        if self.asked.replace(true) {
            return;
        }
        let answered = RcBlock::new(|granted: Bool, error: *mut NSError| {
            // SAFETY: when not null, `error` is an `NSError` that lives as
            // long as this call.
            if let Some(error) = unsafe { error.as_ref() } {
                tracing::warn!(error = %error.localizedDescription(), "notifications could not be asked for");
            } else if !granted.as_bool() {
                tracing::info!("the person allows the app no notifications");
            }
        });
        self.center
            .requestAuthorizationWithOptions_completionHandler(
                UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
                &answered,
            );
    }

    /// The category whose buttons say `buttons`, registered if it is new. A
    /// button answers with its place in the list.
    fn category(&self, buttons: &[String]) -> String {
        let mut categories = self.categories.borrow_mut();
        if let Some((identifier, _)) = categories.get(buttons) {
            return identifier.clone();
        }
        let identifier = format!("snob-{}", categories.len());
        let actions: Vec<Retained<UNNotificationAction>> = buttons
            .iter()
            .enumerate()
            .map(|(at, label)| {
                UNNotificationAction::actionWithIdentifier_title_options(
                    &NSString::from_str(&at.to_string()),
                    &NSString::from_str(label),
                    UNNotificationActionOptions::empty(),
                )
            })
            .collect();
        let category =
            UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
                &NSString::from_str(&identifier),
                &NSArray::from_retained_slice(&actions),
                &NSArray::new(),
                UNNotificationCategoryOptions::empty(),
            );
        categories.insert(buttons.to_vec(), (identifier.clone(), category));
        let all: Vec<Retained<UNNotificationCategory>> = categories
            .values()
            .map(|(_, category)| category.clone())
            .collect();
        self.center
            .setNotificationCategories(&NSSet::from_retained_slice(&all));
        identifier
    }

    /// A copy of `picture` attached, which the system takes away with it.
    fn attached(&self, picture: &Path) -> Option<Retained<UNNotificationAttachment>> {
        static COPIES: AtomicU64 = AtomicU64::new(0);
        // The type is read from the extension, so the copy keeps it.
        let extension = picture.extension()?.to_str()?;
        std::fs::create_dir_all(&self.kept).ok()?;
        let copy = self.kept.join(format!(
            "attached-{}-{}.{extension}",
            std::process::id(),
            COPIES.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::copy(picture, &copy).ok()?;
        let url = NSURL::fileURLWithPath(&NSString::from_str(copy.to_str()?));
        // SAFETY: the options, whose values the framework takes unchecked,
        // are none; the identifier and the address are objects that live
        // past the call.
        let attached = unsafe {
            UNNotificationAttachment::attachmentWithIdentifier_URL_options_error(
                &NSString::from_str(""),
                &url,
                None,
            )
        };
        match attached {
            Ok(attached) => Some(attached),
            Err(error) => {
                tracing::debug!(error = %error.localizedDescription(), "a picture was not attached");
                let _ = std::fs::remove_file(&copy);
                None
            }
        }
    }
}

impl Drop for Center {
    fn drop(&mut self) {
        let going: Vec<String> = self.passing.borrow_mut().drain().collect();
        if !going.is_empty() {
            self.remove(&going);
        }
    }
}

struct Heard {
    answered: Answered,
}

define_class!(
    // SAFETY: `NSObject` asks nothing of a subclass, and `Delegate` has no
    // `Drop`.
    #[unsafe(super(NSObject))]
    #[ivars = Heard]
    struct Delegate;

    // SAFETY: `NSObject`, its superclass, is what implements the protocol.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: the two methods have the selectors and the signatures the
    // protocol declares, and each calls its completion handler once.
    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        // On any thread: what is answered goes on to the app through a
        // channel.
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn pressed(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            done: &block2::DynBlock<dyn Fn()>,
        ) {
            let tag = response.notification().request().identifier().to_string();
            let action = response.actionIdentifier();
            // SAFETY: a constant of the framework, set once it is loaded.
            let itself = &*action == unsafe { UNNotificationDefaultActionIdentifier };
            // The other identifier of the system's, a dismissal, is told
            // only to a category that asks for it, and none does.
            let button = if itself {
                Some(None)
            } else {
                action.to_string().parse::<usize>().ok().map(Some)
            };
            if let Some(button) = button {
                (self.ivars().answered)(&tag, button);
            }
            done.call(());
        }

        // Shown with the app in front too: whether the person is looking
        // is the app's to judge, and it shows none when they are.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn shown(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            done: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            done.call((
                UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List,
            ));
        }
    }
);

impl Delegate {
    fn new(answered: Answered) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Heard { answered });
        // SAFETY: `init` is the designated initializer of `NSObject`.
        unsafe { msg_send![super(this), init] }
    }
}
