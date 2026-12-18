//! How the account, session and status tools are told to a client:
//! `snob_status`, `snob_whoami`, `snob_accounts`, `snob_account_use`,
//! `snob_login`, `snob_logout`, `snob_logout_all`, `snob_purge`. They run as use cases
//! (`cases/accounts/`).

use serde_json::json;

use super::{Spec, confirmation};

/// The sections `snob_status` may be narrowed to, in the document's order:
/// the command line's `snob status --<section>`.
pub const STATUS_SECTIONS: [&str; 8] = [
    "session", "budget", "answers", "cooldown", "lists", "watch", "agents", "jobs",
];

pub fn core_specs() -> Vec<Spec> {
    vec![
        Spec {
            name: "snob_status",
            title: "Session, budget and cooldown",
            description: "What snob knows without asking Instagram anything: whether a session \
                          is stored, how much of today's request budget is left, how long \
                          Instagram's answers have been taking, whether the account is cooling \
                          down after a push-back and until when, which lists are stored and how \
                          old they are, the monitor's last runs, what agents were told yes to \
                          in the last 24 hours, the walks running as jobs, and whether a newer \
                          snob is waiting. Sends no request. Call it before anything that walks \
                          a list.",
            input: json!({
                "type": "object",
                "properties": {
                    "sections": {
                        "type": "array",
                        "items": { "type": "string", "enum": STATUS_SECTIONS },
                        "minItems": 1,
                        "maxItems": STATUS_SECTIONS.len(),
                        "uniqueItems": true,
                        "description": "Only these sections, as \"snob status --budget\" \
                                        names them; every section and the updater's state \
                                        when left out. Whatever is named, a cooldown is said \
                                        in exit."
                    }
                },
                "additionalProperties": false
            }),
            read_only: true,
            destructive: false,
            idempotent: true,
            open_world: false,
        },
        Spec {
            name: "snob_whoami",
            title: "Whether the session still works",
            description: "Whose session is stored here and whether Instagram still takes it: \
                          the account (pk and username), where the session came from, when it \
                          was stored and last checked, and alive, which is true when \
                          Instagram answered the check, false when it refused the session, \
                          and null when nothing was checked (not_checked says why: offline, \
                          cooldown, or signed_out). One request to Instagram, none in a \
                          cooldown or with offline, which answers from what is stored. A \
                          session that no longer works comes back as an answer with alive \
                          false and an error, not as a failure: the person signs in again, \
                          which snob_login starts for them. \
                          Call it before a long walk when snob_status says a session is stored \
                          but nothing has used it for a while.",
            input: json!({
                "type": "object",
                "properties": {
                    "offline": {
                        "type": "boolean",
                        "default": false,
                        "description": "Do not ask Instagram: say only what is stored. Sends \
                                        nothing."
                    }
                },
                "additionalProperties": false
            }),
            read_only: true,
            destructive: false,
            idempotent: true,
            open_world: true,
        },
    ]
}

pub fn login_spec() -> Spec {
    Spec {
        name: "snob_login",
        title: "Start a sign-in for the person to do",
        description: "Starts a sign-in to Instagram that the person does themselves, in \
                      snob's own browser: a window on the computer snob runs on, or a link \
                      their client shows them if they choose one there. You are handed nothing \
                      to sign in with: never ask the person for a password, a code or a \
                      session id. Without account it adds one. With account it signs in again \
                      as that one, only after a yes from the person for that one call: the \
                      client asks, or the call comes back with status confirmation_required \
                      and a question to put to them, word for word. Whoever signs in becomes \
                      the active account. The call waits wait_seconds, then answers how it \
                      ended or status waiting; call again to keep waiting, which opens \
                      nothing new. snob gives up after 10 minutes.",
        input: json!({
            "type": "object",
            "properties": {
                "account": {
                    "type": "string",
                    "description": "The account to sign in again as, by username or pk. \
                                    Leave it out to add an account."
                },
                "wait_seconds": {
                    "type": "integer",
                    "minimum": 0,
                    "maximum": crate::login::MOST_WAIT,
                    "default": crate::login::DEFAULT_WAIT,
                    "description": "How long this call waits for the person before it \
                                    answers that it is still waiting."
                },
                "confirmation": confirmation()
            },
            "additionalProperties": false
        }),
        read_only: false,
        destructive: false,
        idempotent: false,
        open_world: true,
    }
}

pub fn logout_spec() -> Spec {
    Spec {
        name: "snob_logout",
        title: "Sign an account out of snob",
        description: "Signs one account out of snob on this machine, only after a yes from \
                      the person for that one call: the client asks, or the call comes back \
                      with status confirmation_required and a question to put to them, word \
                      for word. snob deletes the account's stored session and its browser \
                      profile and stops its running walks; what it stored of the account's \
                      lists stays. Nothing is closed on Instagram's side, where the session \
                      stays active until the person ends it under \"Active sessions\" in the \
                      app. After it, nothing can act as the account until the person signs \
                      in again, which snob_login starts for them. Name the account: \
                      snob_status says which one is signed in. A server not started for \
                      any account signs out only the one it acts as, and refuses another \
                      with not_this_account.",
        input: json!({
            "type": "object",
            "properties": {
                "account": {
                    "type": "string",
                    "description": "The account to sign out, by username or pk."
                },
                "confirmation": confirmation()
            },
            "required": ["account"],
            "additionalProperties": false
        }),
        read_only: false,
        destructive: true,
        idempotent: true,
        // It changes what is on this machine, and reaches nobody.
        open_world: false,
    }
}

pub fn accounts_list_spec() -> Spec {
    Spec {
        name: "snob_accounts",
        title: "The accounts signed in here",
        description: "The accounts signed in to snob on this machine: each one's pk and \
                      username, whether it is the active one (the one a call acts as \
                      when it names none), whether a session is stored for it (session: \
                      null means it was signed out and can act as nobody until the \
                      person signs in again), and when it was last used. Sends nothing: \
                      whether a session still works is snob_whoami's. \
                      One with access not_allowed is not allowed to agents: its note says \
                      how the person allows it, and a call as it is refused. Pass a username or \
                      a pk from here as as_account on any other tool to act as that \
                      account for that call; nothing here changes which one is active.",
        input: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        read_only: true,
        destructive: false,
        idempotent: true,
        open_world: false,
    }
}

/// The tools that change which accounts are here ([`super::ACCOUNT_TOOLS`]).
pub fn account_specs() -> [Spec; 3] {
    [
        Spec {
            name: "snob_account_use",
            title: "Make another account the active one",
            description: "Makes one of the accounts signed in here the active one: the \
                          account every later call that names none acts as, here and in the \
                          person's own terminal. Only after a yes from the person for that \
                          one call: the client asks, or the call comes back with status \
                          confirmation_required and a question to put to them, word for \
                          word. Sends nothing to Instagram. snob_accounts lists the accounts; \
                          to act as one for a single call, pass as_account instead.",
            input: json!({
                "type": "object",
                "properties": {
                    "account": {
                        "type": "string",
                        "description": "The account to make active, by username or pk, as \
                                        snob_accounts lists it."
                    },
                    "confirmation": confirmation()
                },
                "required": ["account"],
                "additionalProperties": false
            }),
            read_only: false,
            destructive: false,
            idempotent: true,
            open_world: false,
        },
        Spec {
            name: "snob_logout_all",
            title: "Sign every account out of snob",
            description: "Signs every account out of snob on this machine, as snob_logout \
                          does one: their stored sessions and browser profiles are deleted \
                          and their running walks stopped; what was stored of their lists \
                          stays. Accounts not allowed to agents are left alone \
                          (left_alone). Only after a yes from the person for that one \
                          call: the client asks, or the call comes back with status \
                          confirmation_required and a question to put to them, word for \
                          word. Nothing is closed on Instagram's side. After it, nothing can \
                          act as any account until the person signs in again, which \
                          snob_login starts for them.",
            input: json!({
                "type": "object",
                "properties": { "confirmation": confirmation() },
                "additionalProperties": false
            }),
            read_only: false,
            destructive: true,
            idempotent: true,
            open_world: false,
        },
        Spec {
            name: "snob_purge",
            title: "Delete what snob keeps on this machine",
            description: "Deletes what snob keeps on this machine: with account, that \
                          account's session, stored lists, jobs and browser profile; without, \
                          everything, every account's, the settings, the monitor's \
                          configuration and secrets, and the MCP key, which may end what this \
                          server accepts. Only the program stays. Accounts not allowed to \
                          agents are left alone, with all else (left_alone). It cannot be \
                          undone. Only \
                          after a yes from the person for that one call: the client asks, or \
                          the call comes back with status confirmation_required and a \
                          question to put to them, word for word. Sends nothing to \
                          Instagram, where sessions stay active until the person ends them.",
            input: json!({
                "type": "object",
                "properties": {
                    "account": {
                        "type": "string",
                        "description": "The one account whose data to delete, by username \
                                        or pk. Leave it out to delete everything."
                    },
                    "confirmation": confirmation()
                },
                "additionalProperties": false
            }),
            read_only: false,
            destructive: true,
            idempotent: true,
            open_world: false,
        },
    ]
}
