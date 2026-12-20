use super::flow::Update;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Looked {
    Current,
    Ready,
    ByItsManager,
    Unreached,
    Off,
}

impl Looked {
    pub fn known(self) -> Option<Update> {
        match self {
            Self::Current => Some(Update::None),
            Self::Ready => Some(Update::Ready),
            Self::ByItsManager => Some(Update::ByItsManager),
            Self::Unreached | Self::Off => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Fetch {
    #[default]
    Idle,
    Going(Option<u8>),
    Staged,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Updates {
    pub asking: bool,
    pub looked: Option<Looked>,
    pub fetch: Fetch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stand {
    Unasked,
    Asking,
    Current,
    Unreached,
    Off,
    Out,
    Fetching(Option<u8>),
    Staged,
    NotFetched,
    Elsewhere,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Check,
    Fetch,
    Restart,
}

impl Updates {
    pub fn stand(&self, knows: Update) -> Stand {
        match self.fetch {
            Fetch::Staged => return Stand::Staged,
            Fetch::Going(percent) => return Stand::Fetching(percent),
            Fetch::Idle | Fetch::Failed => {}
        }
        if self.asking {
            return Stand::Asking;
        }
        match knows {
            Update::Ready | Update::OnAsk if self.fetch == Fetch::Failed => Stand::NotFetched,
            Update::Ready | Update::OnAsk => Stand::Out,
            Update::ByItsManager => Stand::Elsewhere,
            Update::Unknown | Update::None => match self.looked {
                Some(Looked::Current) => Stand::Current,
                Some(Looked::Unreached) => Stand::Unreached,
                Some(Looked::Off) => Stand::Off,
                _ => Stand::Unasked,
            },
        }
    }
}

impl Stand {
    pub fn press(self) -> Option<Press> {
        match self {
            Self::Unasked | Self::Current | Self::Unreached | Self::Elsewhere => Some(Press::Check),
            Self::Out | Self::NotFetched => Some(Press::Fetch),
            Self::Staged => Some(Press::Restart),
            Self::Asking | Self::Fetching(_) | Self::Off => None,
        }
    }

    pub fn offers(self) -> Press {
        match self {
            Self::Out | Self::NotFetched | Self::Fetching(_) => Press::Fetch,
            Self::Staged => Press::Restart,
            _ => Press::Check,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(asking: bool, looked: Option<Looked>, fetch: Fetch) -> Updates {
        Updates {
            asking,
            looked,
            fetch,
        }
    }

    #[test]
    fn the_button_looks_then_fetches_then_starts_again() {
        let fresh = Updates::default();
        assert_eq!(fresh.stand(Update::Unknown), Stand::Unasked);
        assert_eq!(fresh.stand(Update::None), Stand::Unasked);
        assert_eq!(Stand::Unasked.press(), Some(Press::Check));

        let asking = with(true, None, Fetch::Idle);
        assert_eq!(asking.stand(Update::None), Stand::Asking);
        assert_eq!(Stand::Asking.press(), None);
        assert_eq!(Stand::Asking.offers(), Press::Check);

        let current = with(false, Some(Looked::Current), Fetch::Idle);
        assert_eq!(current.stand(Update::None), Stand::Current);
        assert_eq!(Stand::Current.press(), Some(Press::Check));

        let out = with(false, Some(Looked::Ready), Fetch::Idle);
        assert_eq!(out.stand(Update::Ready), Stand::Out);
        assert_eq!(Stand::Out.press(), Some(Press::Fetch));

        let going = with(false, Some(Looked::Ready), Fetch::Going(Some(40)));
        assert_eq!(going.stand(Update::Ready), Stand::Fetching(Some(40)));
        assert_eq!(Stand::Fetching(Some(40)).press(), None);
        assert_eq!(Stand::Fetching(None).offers(), Press::Fetch);

        let staged = with(false, Some(Looked::Ready), Fetch::Staged);
        assert_eq!(staged.stand(Update::Ready), Stand::Staged);
        assert_eq!(Stand::Staged.press(), Some(Press::Restart));
    }

    #[test]
    fn a_fetch_that_failed_is_offered_again() {
        let failed = with(false, None, Fetch::Failed);
        assert_eq!(failed.stand(Update::Ready), Stand::NotFetched);
        assert_eq!(Stand::NotFetched.press(), Some(Press::Fetch));
    }

    #[test]
    fn a_version_the_start_found_for_a_press_is_offered_for_download() {
        let stand = Updates::default().stand(Update::OnAsk);
        assert_eq!(stand, Stand::Out);
        assert_eq!(stand.press(), Some(Press::Fetch));
        let failed = with(false, None, Fetch::Failed);
        assert_eq!(failed.stand(Update::OnAsk), Stand::NotFetched);
    }

    #[test]
    fn a_copy_something_else_updates_is_never_offered_an_install() {
        for updates in [
            Updates::default(),
            with(false, Some(Looked::ByItsManager), Fetch::Idle),
            with(false, Some(Looked::ByItsManager), Fetch::Failed),
        ] {
            let stand = updates.stand(Update::ByItsManager);
            assert_eq!(stand, Stand::Elsewhere);
            assert_eq!(stand.press(), Some(Press::Check));
            assert_eq!(stand.offers(), Press::Check);
        }
    }

    #[test]
    fn a_check_nobody_answered_is_not_said_as_up_to_date() {
        let unreached = with(false, Some(Looked::Unreached), Fetch::Idle);
        assert_eq!(unreached.stand(Update::None), Stand::Unreached);
        assert_eq!(Looked::Unreached.known(), None);
        let off = with(false, Some(Looked::Off), Fetch::Idle);
        assert_eq!(off.stand(Update::None), Stand::Off);
        assert_eq!(Stand::Off.press(), None);
        assert_eq!(Looked::Off.known(), None);
        assert_eq!(unreached.stand(Update::Ready), Stand::Out);
        assert_eq!(Looked::Current.known(), Some(Update::None));
        assert_eq!(Looked::Ready.known(), Some(Update::Ready));
        assert_eq!(Looked::ByItsManager.known(), Some(Update::ByItsManager));
    }
}
