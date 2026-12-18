//! `snob_post_likers` on its use case.

use super::*;

/// The use case a likers call is planned as.
fn case_of(args: Value) -> Box<dyn crate::tools::case::Case> {
    match prepare("snob_post_likers", args.as_object().unwrap(), READS)
        .unwrap()
        .action
    {
        ToolAction::Case(case) => case,
        other => panic!("snob_post_likers is not planned as a use case: {other:?}"),
    }
}

/// A post's likers run inline as their use case, a read offered with the
/// reads alone, asked about by the use case ahead; a yes is bound to the
/// post by its code, however its link was spelled, and to the account.
#[test]
fn the_likers_tool_is_its_use_case_bound_to_the_post() {
    let planned = plan(
        "snob_post_likers",
        json!({"link": "DTYHCKvDNxy"}).as_object().unwrap(),
        READS,
    )
    .unwrap();
    assert_eq!(planned.spends, Spends::Reads);
    assert_eq!(planned.run, Run::Inline);
    assert!(planned.ask.is_none(), "asked by its use case");
    let case = case_of(json!({"link": "DTYHCKvDNxy"}));
    assert_eq!(case.spec().name, "likers");
    assert_eq!(case.spec().sends, snob_engine::api::Sends::Reads);
    assert_eq!(case.spec().held, snob_engine::api::WhenHeld::Refuse);

    let bound = |link: &str| case_of(json!({ "link": link })).binding("snob_post_likers", None);
    let plain = bound("DTYHCKvDNxy");
    assert_eq!(
        bound("https://www.instagram.com/p/DTYHCKvDNxy/liked_by/?igsh=c2hhcmVk"),
        plain
    );
    assert!(!plain.contains("instagram.com"), "{plain}");
    assert_ne!(bound("AAAAAAAAAAC"), plain);
    let as_one = case_of(json!({"link": "DTYHCKvDNxy"}))
        .binding("snob_post_likers", Some(snob_core::Pk::new(42)));
    let as_another = case_of(json!({"link": "DTYHCKvDNxy"}))
        .binding("snob_post_likers", Some(snob_core::Pk::new(43)));
    assert_ne!(as_one, as_another);
}

/// A link that names no post, or no link, is refused before anything is
/// asked, and the refusal never says back what was given.
#[test]
fn a_link_that_names_no_post_is_refused_without_saying_it_back() {
    for wrong in [
        json!({"link": "https://example.com/x/c2hhcmVk/"}),
        json!({"link": "c2hhcmVk c2hhcmVk"}),
        json!({"link": 7}),
        json!({}),
        json!({"link": "DTYHCKvDNxy", "account": "someone"}),
    ] {
        match call("snob_post_likers", wrong.clone()) {
            Err(Unplannable::Invalid(why)) => {
                assert!(!why.contains("c2hhcmVk"), "{why}");
                assert!(!why.contains("example"), "{why}");
            }
            other => panic!("{wrong}: {other:?}"),
        }
    }
}
