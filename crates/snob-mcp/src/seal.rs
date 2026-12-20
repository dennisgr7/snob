use snob_engine::platform::system::sync;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use base64::Engine as _;
use snob_core::secret::Secret;

const MOST_SPENT: usize = 4096;

const MAC_DIGITS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Form,
    Chat,
    Card,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Form => "form",
            Kind::Chat => "chat",
            Kind::Card => "card",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spoiled {
    NotThisCall,
    Expired,
    Used,
    Crowded,
}

#[derive(Debug, Clone)]
pub struct Ticket {
    pub token: String,
    pub expires_at: SystemTime,
}

pub struct Sealer {
    key: Secret,
    born: Instant,
    spent: Mutex<HashMap<[u8; 16], u64>>,
}

impl Sealer {
    pub fn new() -> anyhow::Result<Self> {
        let mut key = [0u8; 32];
        crate::random::fill_random(&mut key)?;
        let sealer = Self::with_key(&key);
        zeroize::Zeroize::zeroize(&mut key);
        Ok(sealer)
    }

    fn with_key(key: &[u8]) -> Self {
        Self {
            key: Secret::new(base64::engine::general_purpose::STANDARD.encode(key)),
            born: Instant::now(),
            spent: Mutex::new(HashMap::new()),
        }
    }

    pub fn issue(&self, kind: Kind, binding: &str, life: Duration) -> anyhow::Result<Ticket> {
        let mut nonce = [0u8; 16];
        crate::random::fill_random(&mut nonce)?;
        Ok(Ticket {
            token: self.token(
                kind,
                binding,
                &nonce,
                self.now().saturating_add(life.as_secs()),
            ),
            expires_at: SystemTime::now() + life,
        })
    }

    pub fn redeem(&self, kind: Kind, token: &str, binding: &str) -> Result<(), Spoiled> {
        self.redeem_at(kind, token, binding, self.now())
    }

    fn now(&self) -> u64 {
        self.born.elapsed().as_secs()
    }

    fn token(&self, kind: Kind, binding: &str, nonce: &[u8; 16], until: u64) -> String {
        let nonce = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(nonce);
        let until = until.to_string();
        let mac = self.mac(kind, &nonce, &until, binding);
        format!("{nonce}.{until}.{mac}")
    }

    fn mac(&self, kind: Kind, nonce: &str, until: &str, binding: &str) -> String {
        let body = format!("snob-mcp/{}\0{nonce}\0{until}\0{binding}", kind.name());
        let signed = snob_core::watch::sign::sign(&body, &self.key);
        let hex = signed.strip_prefix("sha256=").unwrap_or(&signed);
        hex.chars().take(MAC_DIGITS).collect()
    }

    fn redeem_at(&self, kind: Kind, token: &str, binding: &str, now: u64) -> Result<(), Spoiled> {
        let mut parts = token.split('.');
        let (Some(nonce), Some(until), Some(mac), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(Spoiled::NotThisCall);
        };
        let expected = self.mac(kind, nonce, until, binding);
        if !snob_core::watch::sign::same(expected.as_bytes(), mac.as_bytes()) {
            return Err(Spoiled::NotThisCall);
        }
        let (Ok(until), Some(nonce)) = (until.parse::<u64>(), nonce_of(nonce)) else {
            return Err(Spoiled::NotThisCall);
        };
        if now > until {
            return Err(Spoiled::Expired);
        }
        let mut spent = sync::lock(&self.spent);
        spent.retain(|_, until| *until >= now);
        if spent.contains_key(&nonce) {
            return Err(Spoiled::Used);
        }
        if spent.len() >= MOST_SPENT {
            return Err(Spoiled::Crowded);
        }
        spent.insert(nonce, until);
        Ok(())
    }
}

fn nonce_of(text: &str) -> Option<[u8; 16]> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(text)
        .ok()?
        .try_into()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIFE: u64 = 600;

    fn sealer() -> Sealer {
        Sealer::with_key(&[7; 32])
    }

    fn ticket(sealer: &Sealer, kind: Kind, binding: &str, nonce: u8, at: u64) -> String {
        sealer.token(kind, binding, &[nonce; 16], at + LIFE)
    }

    #[test]
    fn a_ticket_redeems_once() {
        let sealer = sealer();
        let issued = sealer
            .issue(Kind::Form, "follow a", Duration::from_secs(LIFE))
            .unwrap();
        assert_eq!(sealer.redeem(Kind::Form, &issued.token, "follow a"), Ok(()));
        assert_eq!(
            sealer.redeem(Kind::Form, &issued.token, "follow a"),
            Err(Spoiled::Used)
        );
        let other = sealer
            .issue(Kind::Form, "follow a", Duration::from_secs(LIFE))
            .unwrap();
        assert_ne!(other.token, issued.token, "each ticket has its own nonce");
        assert_eq!(sealer.redeem(Kind::Form, &other.token, "follow a"), Ok(()));
    }

    #[test]
    fn a_ticket_redeems_only_for_its_own_kind_and_command() {
        let sealer = sealer();
        let form = ticket(&sealer, Kind::Form, "follow a", 1, 0);
        assert_eq!(
            sealer.redeem_at(Kind::Chat, &form, "follow a", 0),
            Err(Spoiled::NotThisCall)
        );
        assert_eq!(
            sealer.redeem_at(Kind::Form, &form, "follow b", 0),
            Err(Spoiled::NotThisCall)
        );
        assert_eq!(
            Sealer::with_key(&[8; 32]).redeem_at(Kind::Form, &form, "follow a", 0),
            Err(Spoiled::NotThisCall),
            "another key, another server"
        );
        assert_eq!(sealer.redeem_at(Kind::Form, &form, "follow a", 0), Ok(()));
    }

    #[test]
    fn a_card_s_ticket_and_the_others_never_stand_in_for_each_other() {
        let sealer = sealer();
        let card = ticket(&sealer, Kind::Card, "follow a", 1, 0);
        for other in [Kind::Form, Kind::Chat] {
            assert_eq!(
                sealer.redeem_at(other, &card, "follow a", 0),
                Err(Spoiled::NotThisCall),
                "{other:?}"
            );
            let theirs = ticket(&sealer, other, "follow a", 2, 0);
            assert_eq!(
                sealer.redeem_at(Kind::Card, &theirs, "follow a", 0),
                Err(Spoiled::NotThisCall),
                "{other:?}"
            );
        }
        assert_eq!(sealer.redeem_at(Kind::Card, &card, "follow a", 0), Ok(()));
        assert_eq!(
            sealer.redeem_at(Kind::Card, &card, "follow a", 0),
            Err(Spoiled::Used)
        );
    }

    #[test]
    fn a_ticket_expires() {
        let sealer = sealer();
        let late = ticket(&sealer, Kind::Form, "follow a", 1, 0);
        assert_eq!(
            sealer.redeem_at(Kind::Form, &late, "follow a", LIFE + 1),
            Err(Spoiled::Expired)
        );
        let last = ticket(&sealer, Kind::Form, "follow a", 2, 0);
        assert_eq!(
            sealer.redeem_at(Kind::Form, &last, "follow a", LIFE),
            Ok(()),
            "good to its last second"
        );
    }

    #[test]
    fn a_ticket_for_another_call_spends_nothing() {
        let sealer = sealer();
        let mine = ticket(&sealer, Kind::Form, "list b", 1, 0);
        for _ in 0..3 {
            assert_eq!(
                sealer.redeem_at(Kind::Form, &mine, "list c", 0),
                Err(Spoiled::NotThisCall)
            );
        }
        assert_eq!(sealer.redeem_at(Kind::Form, &mine, "list b", 0), Ok(()));
    }

    #[test]
    fn a_changed_nonce_time_or_mac_is_not_this_call() {
        let sealer = sealer();
        let good = ticket(&sealer, Kind::Form, "follow a", 1, 0);
        let parts: Vec<&str> = good.split('.').collect();
        let (nonce, until, mac) = (parts[0], parts[1], parts[2]);
        let other_nonce = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([2u8; 16]);
        let flipped: String = mac
            .chars()
            .enumerate()
            .map(|(i, c)| {
                if i == 0 && c == '0' {
                    '1'
                } else if i == 0 {
                    '0'
                } else {
                    c
                }
            })
            .collect();
        for changed in [
            format!("{other_nonce}.{until}.{mac}"),
            format!("{nonce}.{}.{mac}", LIFE * 10),
            format!("{nonce}.+{until}.{mac}"),
            format!("{nonce}.{until}.{flipped}"),
            format!("{nonce}.{until}.{}", &mac[..MAC_DIGITS - 1]),
            format!("{nonce}.{until}"),
            format!("{good}.more"),
            String::new(),
            "not a ticket".into(),
        ] {
            assert_eq!(
                sealer.redeem_at(Kind::Form, &changed, "follow a", 0),
                Err(Spoiled::NotThisCall),
                "{changed}"
            );
        }
        assert_eq!(sealer.redeem_at(Kind::Form, &good, "follow a", 0), Ok(()));
    }

    #[test]
    fn pruning_forgets_only_expired_tickets() {
        let sealer = sealer();
        let early = ticket(&sealer, Kind::Form, "list a", 1, 0);
        let later = ticket(&sealer, Kind::Form, "list a", 2, 100);
        assert_eq!(sealer.redeem_at(Kind::Form, &early, "list a", 0), Ok(()));
        assert_eq!(sealer.redeem_at(Kind::Form, &later, "list a", 100), Ok(()));

        let next = ticket(&sealer, Kind::Form, "list a", 3, LIFE + 1);
        assert_eq!(
            sealer.redeem_at(Kind::Form, &next, "list a", LIFE + 1),
            Ok(())
        );
        let spent = sealer.spent.lock().unwrap();
        assert!(!spent.contains_key(&[1; 16]), "expired, forgotten");
        assert!(spent.contains_key(&[2; 16]), "still in time, kept");
        assert!(spent.contains_key(&[3; 16]));
        drop(spent);
        assert_eq!(
            sealer.redeem_at(Kind::Form, &later, "list a", LIFE + 1),
            Err(Spoiled::Used)
        );
        assert_eq!(
            sealer.redeem_at(Kind::Form, &early, "list a", LIFE + 1),
            Err(Spoiled::Expired),
            "forgotten, and still refused"
        );
    }

    #[test]
    fn a_full_set_refuses_rather_than_forgets_a_ticket_in_time() {
        let sealer = sealer();
        {
            let mut spent = sealer.spent.lock().unwrap();
            for n in 0..MOST_SPENT as u32 {
                let mut nonce = [0xff; 16];
                nonce[..4].copy_from_slice(&n.to_be_bytes());
                spent.insert(nonce, LIFE);
            }
        }
        let one_more = ticket(&sealer, Kind::Form, "list a", 1, 0);
        assert_eq!(
            sealer.redeem_at(Kind::Form, &one_more, "list a", 0),
            Err(Spoiled::Crowded)
        );
        let later = ticket(&sealer, Kind::Form, "list a", 2, LIFE + 1);
        assert_eq!(
            sealer.redeem_at(Kind::Form, &later, "list a", LIFE + 1),
            Ok(())
        );
    }
}
