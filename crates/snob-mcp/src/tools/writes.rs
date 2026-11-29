//! How the write tools are told to a client: `snob_follow`, `snob_unfollow`,
//! `snob_like`, `snob_unlike`. They run as use cases (`cases/writes/`).

use serde_json::json;

use super::{Spec, confirmation};

pub fn specs() -> [Spec; 4] {
    [
        Spec {
            name: "snob_follow",
            title: "Follow an account",
            description: "Follows one account (for a private one, sends a follow request), only after a \
                          yes from the person for that one call, every time: the client asks, or the \
                          call comes back with status confirmation_required and a question to put to \
                          them, word for word. One account per call: the write budget allows a burst \
                          of three and then one every fifteen minutes, and a call that would wait \
                          longer than the server allows is refused with nothing sent. Agents may \
                          make only a few writes (follows, unfollows and likes) a day on the account \
                          (ten unless the server was started with another --max-writes-per-day); \
                          past that the call \
                          comes back mcp_write_cap with nothing sent, and the person can still make \
                          it in their own terminal. Each one is recorded where the person sees it \
                          (snob status). Following notifies the other person, and unfollowing does \
                          not take that back.",
            input: json!({
                "type": "object",
                "properties": {
                    "account": { "type": "string", "description": "By username." },
                    "confirmation": confirmation()
                },
                "required": ["account"],
                "additionalProperties": false
            }),
            read_only: false,
            destructive: true,
            idempotent: true,
            open_world: true,
        },
        Spec {
            name: "snob_unfollow",
            title: "Unfollow an account",
            description: "Unfollows one account, or withdraws a pending follow request, only after a yes \
                          from the person for that one call, every time, asked as for snob_follow. One \
                          account per call, on the same write budget and the same daily cap as \
                          following.",
            input: json!({
                "type": "object",
                "properties": {
                    "account": { "type": "string", "description": "By username." },
                    "confirmation": confirmation()
                },
                "required": ["account"],
                "additionalProperties": false
            }),
            read_only: false,
            destructive: true,
            idempotent: true,
            open_world: true,
        },
        Spec {
            name: "snob_like",
            title: "Like a reel",
            description: "Likes one reel, named by its link or its code, only after a yes from the \
                          person for that one call, every time: the client asks, or the call comes \
                          back with status confirmation_required and a question to put to them, word \
                          for word. A post is refused with nothing sent, a post's link before \
                          anything is read and any other item once the reel's own page says it is \
                          not a reel (not_a_reel): snob likes reels alone. The reel's page is read \
                          first, then the like goes from snob's browser; one already liked is \
                          answered as such with nothing more sent. A like counts toward the same \
                          daily cap on agents' writes as a follow (mcp_write_cap past it, nothing \
                          sent), and is recorded where the person sees it (snob status). Liking \
                          notifies the reel's author.",
            input: json!({
                "type": "object",
                "properties": {
                    "reel": {
                        "type": "string",
                        "description": "The reel's link (instagram.com/reel/<code>/) or \
                                        its code. A post's link is refused."
                    },
                    "confirmation": confirmation()
                },
                "required": ["reel"],
                "additionalProperties": false
            }),
            read_only: false,
            destructive: true,
            idempotent: true,
            open_world: true,
        },
        Spec {
            name: "snob_unlike",
            title: "Take back a like of a reel",
            description: "Takes back the like of one reel, named by its link or its code, only after \
                          a yes from the person for that one call, every time, asked as for \
                          snob_like. A post is refused as by snob_like, and one not liked is \
                          answered as such with nothing more sent. It counts toward the same daily \
                          cap.",
            input: json!({
                "type": "object",
                "properties": {
                    "reel": {
                        "type": "string",
                        "description": "The reel's link (instagram.com/reel/<code>/) or \
                                        its code. A post's link is refused."
                    },
                    "confirmation": confirmation()
                },
                "required": ["reel"],
                "additionalProperties": false
            }),
            read_only: false,
            destructive: true,
            idempotent: true,
            open_world: true,
        },
    ]
}
