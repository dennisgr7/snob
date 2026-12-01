//! The tests of `import`.

use std::io::Write;

use super::*;

/// One entry in the shape every recent export uses.
fn entry(name: &str) -> String {
    format!(
        r#"{{"title":"","media_list_data":[],"string_list_data":
               [{{"href":"https://www.instagram.com/{name}","value":"{name}",
                  "timestamp":1704067200}}]}}"#
    )
}

fn wrapped(key: &str, names: &[&str]) -> String {
    let items: Vec<String> = names.iter().map(|n| entry(n)).collect();
    format!(r#"{{"{key}":[{}]}}"#, items.join(","))
}

fn bare(names: &[&str]) -> String {
    let items: Vec<String> = names.iter().map(|n| entry(n)).collect();
    format!("[{}]", items.join(","))
}

/// A follower's row as the HTML export writes it: the name is the link
/// text and the link is the plain profile address.
fn follower_row(name: &str) -> String {
    format!(
        r#"<div class="pam _3-95 _2ph- _a6-g uiBoxWhite noborder"><div class="_a6-p"><div><div><a target="_blank" href="https://www.instagram.com/{name}">{name}</a></div><div>03. Sept. 2026, 9:33 pm</div></div></div></div>"#
    )
}

/// A followed account's row: the name is a heading, the link is the app's
/// deep link, and the link text is the address itself.
fn following_row(name: &str) -> String {
    format!(
        r#"<div class="pam _3-95 _2ph- _a6-g uiBoxWhite noborder"><h2 class="_3-95 _2pim _a6-h _a6-i">{name}</h2><div class="_a6-p"><div><div><a target="_blank" href="https://www.instagram.com/_u/{name}">https://www.instagram.com/_u/{name}</a></div><div>08. Sept. 2026, 3:54 pm</div></div></div></div>"#
    )
}

/// A whole page, with the boilerplate a real one carries around the rows:
/// a base href, a stylesheet with links in it, a logo, a heading in the
/// account's language and the moment the export was built.
fn page(heading: &str, rows: &str) -> String {
    format!(
        r#"<html><head><meta http-equiv="Content-Type" content="text/html; charset=UTF-8" /><base href="../../" /><style type="text/css" nonce="x">a{{color:#385898}}.s{{background:url(https://static.xx.fbcdn.net/rsrc.php/v4/yB/r/x.png)}}</style><title></title></head><body class="_5vb_ _2yq _a7o5"><div class="_li"><div class="_as_0" style="background:white"><img src="files/Instagram-Logo.png" height="28" alt="Instagram" /></div><div class="_a705"><header class="_as-_ _a70a" aria-labelledby="u_0_1t_Ib"><div class="_a70d"><h1 id="u_0_1t_Ib">{heading}</h1><aside role="contentinfo" class="_aoaa"><time datetime="2026-09-09T08:16Z">2026-09-09T08:16Z</time></aside></div></header><main class="_a706" role="main">{rows}</main></div></div></body></html>"#
    )
}

fn followers_page(names: &[&str]) -> String {
    let rows: String = names.iter().map(|n| follower_row(n)).collect();
    page("Follower", &rows)
}

fn following_page(names: &[&str]) -> String {
    let rows: String = names.iter().map(|n| following_row(n)).collect();
    page("Abonniert", &rows)
}

#[test]
fn it_reads_the_wrapped_shape() {
    let names = usernames_from_json(
        &wrapped("relationships_following", &["ann", "bob"]),
        Which::Following,
    )
    .unwrap();
    assert_eq!(names, vec!["ann", "bob"]);
}

/// The older exports handed followers over as a naked array.
#[test]
fn it_reads_the_bare_array_shape() {
    assert_eq!(
        usernames_from_json(&bare(&["ann"]), Which::Followers).unwrap(),
        vec!["ann"]
    );
}

/// The wrapper key has been renamed before, so an unfamiliar one must not
/// stop it working.
#[test]
fn an_unfamiliar_wrapper_key_still_works() {
    let names = usernames_from_json(
        &wrapped("relationships_something_new", &["ann"]),
        Which::Followers,
    )
    .unwrap();
    assert_eq!(names, vec!["ann"]);
}

/// Two arrays and no known key is ambiguous. Guessing would give a
/// confident wrong answer, which is worse than saying so.
#[test]
fn an_ambiguous_object_is_refused() {
    let json = format!(r#"{{"a":[{}],"b":[{}]}}"#, entry("ann"), entry("bob"));
    assert!(usernames_from_json(&json, Which::Followers).is_err());
}

#[test]
fn entries_without_a_username_are_skipped() {
    let json = format!(
        r#"[{},{{"string_list_data":[]}},{{"string_list_data":[{{"href":"x"}}]}}]"#,
        entry("ann")
    );
    assert_eq!(
        usernames_from_json(&json, Which::Followers).unwrap(),
        vec!["ann"]
    );
}

/// The following list's entries carry the app's deep link, and — on the
/// evidence of the HTML rendered from the same data — may carry the
/// address where the name is expected. Both have to read as the name.
#[test]
fn a_following_entry_is_read_from_its_deep_link() {
    let json = r#"{"relationships_following":[
            {"title":"ann","media_list_data":[],"string_list_data":[
                {"href":"https://www.instagram.com/_u/ann",
                 "value":"https://www.instagram.com/_u/ann","timestamp":1}]},
            {"title":"bob","media_list_data":[],"string_list_data":[
                {"href":"https://www.instagram.com/_u/bob","value":"bob","timestamp":2}]}
        ]}"#;
    assert_eq!(
        usernames_from_json(json, Which::Following).unwrap(),
        vec!["ann", "bob"]
    );
}

/// If the link and the value both move, the title is the last place the
/// name can be; and a title that is not a name is not taken for one.
#[test]
fn the_title_is_the_fallback_and_only_when_it_is_a_name() {
    let json = r#"[{"title":"ann","string_list_data":[]},
                       {"title":"Ann Smith","string_list_data":[]}]"#;
    assert_eq!(
        usernames_from_json(json, Which::Following).unwrap(),
        vec!["ann"]
    );
}

/// A file carrying both keys must hand back the one it was opened for.
/// Taking the other would swap fans with unfollowers and say nothing.
#[test]
fn a_file_holding_both_keys_yields_the_list_it_was_read_for() {
    let json = format!(
        r#"{{"relationships_followers":[{}],"relationships_following":[{}]}}"#,
        entry("follower"),
        entry("followed")
    );
    assert_eq!(
        usernames_from_json(&json, Which::Followers).unwrap(),
        vec!["follower"]
    );
    assert_eq!(
        usernames_from_json(&json, Which::Following).unwrap(),
        vec!["followed"]
    );
}

/// If the shape moves again, entries that yield no username at all have to
/// be an error. Reporting an empty list would mark everyone on the other
/// side as an unfollower, confidently and wrongly.
#[test]
fn entries_that_yield_no_names_are_an_error_not_an_empty_list() {
    let json = r#"[{"title":"","string_list_data":[{"href":"https://x/ann"}]},
                       {"title":"","string_list_data":[{"href":"https://x/bob"}]}]"#;
    let error = usernames_from_json(json, Which::Followers).unwrap_err();
    assert!(error.to_string().contains("no usernames"), "{error}");

    // A genuinely empty list is still fine: some accounts follow nobody.
    assert!(
        usernames_from_json("[]", Which::Followers)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn capitalization_does_not_split_one_account_in_two() {
    let names = usernames_from_json(&bare(&["Ann"]), Which::Followers).unwrap();
    assert_eq!(names, vec!["ann"]);
}

/// The HTML follower page: names are link text and plain profile links.
#[test]
fn it_reads_the_html_follower_page() {
    let names = usernames_from_html(&followers_page(&["ann", "bob.b", "c_3"])).unwrap();
    assert_eq!(names, vec!["ann", "bob.b", "c_3"]);
}

/// The HTML following page: names are headings, links are the app's deep
/// links and the link text is the address. The name still comes out.
#[test]
fn it_reads_the_html_following_page() {
    let names = usernames_from_html(&following_page(&["ann", "Bob"])).unwrap();
    assert_eq!(names, vec!["ann", "bob"]);
}

/// The heading, the date and the stylesheet's own addresses are in the
/// account's language or on other hosts, and none of them is a name.
#[test]
fn the_boilerplate_around_the_rows_yields_no_names() {
    let names = usernames_from_html(&followers_page(&["ann"])).unwrap();
    assert_eq!(names, vec!["ann"]);

    // A page with nothing on it is an empty list, not an error.
    assert!(
        usernames_from_html(&page("Follower", ""))
            .unwrap()
            .is_empty()
    );
}

/// The other files in the same folder write the name into a table cell
/// with no link. A page shaped like that is a changed shape, not an empty
/// list.
#[test]
fn rows_without_profile_links_are_an_error_not_an_empty_list() {
    let rows = r#"<div class="pam"><div class="_a6-p"><table><tr><td>Name</td><td>ann</td></tr></table></div><div>03. Sept. 2026</div></div>"#;
    let error = usernames_from_html(&page("Follower", rows)).unwrap_err();
    assert!(error.to_string().contains("no profile links"), "{error}");
}

#[test]
fn a_profile_link_is_read_in_every_spelling_and_nothing_else_is() {
    for (href, expected) in [
        ("https://www.instagram.com/ann", Some("ann")),
        ("https://www.instagram.com/ann/", Some("ann")),
        ("https://www.instagram.com/_u/ann", Some("ann")),
        ("https://instagram.com/Ann.B_2", Some("ann.b_2")),
        ("http://www.instagram.com/ann?igsh=abc&x=1", Some("ann")),
        ("https://www.instagram.com/ann#top", Some("ann")),
        // Not profiles.
        ("https://www.instagram.com/p/C1a2b3/", None),
        ("https://www.instagram.com/explore/tags/x/", None),
        ("https://www.instagram.com/_u/", None),
        ("https://www.instagram.com/", None),
        ("https://www.instagram.com", None),
        // Not Instagram.
        ("https://static.xx.fbcdn.net/rsrc.php/v4/x.png", None),
        ("https://www.instagram.com.evil.example/ann", None),
        ("../../", None),
        ("files/Instagram-Logo.png", None),
        ("", None),
    ] {
        assert_eq!(
            username_in_profile_link(href).as_deref(),
            expected,
            "{href}"
        );
    }
}

/// A file made to be slow: each ampersand of an address used to be
/// searched to the address's end for its semicolon, which for an address
/// of megabytes of them is hours. Bounded, it is read in one pass and
/// comes out as it went in.
#[test]
fn an_address_of_open_entities_is_read_in_one_pass() {
    let ampersands = "&".repeat(2_000_000);
    let began = std::time::Instant::now();
    let decoded = decode_entities(&format!("{ampersands};"));
    assert_eq!(decoded.len(), 2_000_001);
    assert!(decoded.ends_with("&;"));
    assert!(
        began.elapsed() < std::time::Duration::from_secs(30),
        "{:?}",
        began.elapsed()
    );
    // Multi-byte text right after the ampersand: the bound cuts no
    // character in half.
    let wide = "\u{4e2d}".repeat(9);
    assert_eq!(decode_entities(&format!("&{wide};")), format!("&{wide};"));
    assert_eq!(decode_entities("&#x10FFFF;"), "\u{10FFFF}");
}

#[test]
fn entities_in_an_address_are_decoded_first() {
    assert_eq!(decode_entities("a&amp;b"), "a&b");
    assert_eq!(decode_entities("&#064;ann"), "@ann");
    assert_eq!(decode_entities("&#x40;ann"), "@ann");
    assert_eq!(decode_entities("&quot;&apos;&lt;&gt;"), "\"'<>");
    // Left as they came: an unknown entity, a bare ampersand, one unclosed.
    assert_eq!(decode_entities("&bogus;&"), "&bogus;&");
    assert_eq!(decode_entities("a & b"), "a & b");
    assert_eq!(decode_entities("&#zz;"), "&#zz;");

    let row =
        r#"<main><div><a href="https://www.instagram.com/ann?a=1&amp;b=2">ann</a></div></main>"#;
    assert_eq!(usernames_from_html(row).unwrap(), vec!["ann"]);
}

#[test]
fn it_recognizes_the_files_and_leaves_the_neighbors_alone() {
    let followers = |shape| {
        Some(Listed {
            which: Which::Followers,
            shape,
        })
    };
    let following = |shape| {
        Some(Listed {
            which: Which::Following,
            shape,
        })
    };
    assert_eq!(
        list_in("connections/followers_and_following/followers_1.json"),
        followers(Shape::Json)
    );
    assert_eq!(list_in("followers.json"), followers(Shape::Json));
    assert_eq!(list_in("followers_12.json"), followers(Shape::Json));
    assert_eq!(
        list_in("connections/followers_and_following/following.json"),
        following(Shape::Json)
    );
    assert_eq!(list_in("following_2.json"), following(Shape::Json));
    assert_eq!(
        list_in("connections/followers_and_following/followers_1.html"),
        followers(Shape::Html)
    );
    assert_eq!(list_in("following.html"), following(Shape::Html));

    // Different relationships that must not be counted as either.
    assert_eq!(list_in("follow_requests_sent.json"), None);
    assert_eq!(list_in("pending_follow_requests.json"), None);
    assert_eq!(list_in("recently_unfollowed_profiles.json"), None);
    assert_eq!(list_in("recently_unfollowed_profiles.html"), None);
    assert_eq!(list_in("follow_requests_you've_received.html"), None);
    assert_eq!(list_in("followers_and_following.html"), None);
    assert_eq!(list_in("followers_extra.json"), None);
    assert_eq!(list_in("followers_1.txt"), None);
}

/// An export extracted into a folder, laid out as Instagram lays it out,
/// with the files around the lists that a real one has.
fn folder(files: &[(&str, String)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, body) in files {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }
    dir
}

/// A small export with one of everything: a friend, a fan, an unfollower.
fn small_export() -> tempfile::TempDir {
    folder(&[
        ("start_here.html", page("Start", "")),
        (
            "connections/followers_and_following/followers_1.html",
            followers_page(&["ann", "bob"]),
        ),
        (
            "connections/followers_and_following/following.html",
            following_page(&["bob", "dan"]),
        ),
        (
            "connections/followers_and_following/recently_unfollowed_profiles.html",
            page("Left", "<div><table><tr><td>ann</td></tr></table></div>"),
        ),
        (
            "your_instagram_activity/messages/inbox/x_1/message_1.html",
            page(
                "Chat",
                r#"<div><a href="https://www.instagram.com/zed">zed</a></div>"#,
            ),
        ),
    ])
}

#[test]
fn an_extracted_html_export_is_read_from_its_folder() {
    let dir = small_export();
    let (shape, export) = read_export(dir.path()).unwrap();
    assert_eq!(shape, Shape::Html);
    let analysis = analyze(&export);
    assert_eq!(analysis.followers, 2);
    assert_eq!(analysis.following, 2);
    assert_eq!(analysis.friends, vec!["bob"]);
    assert_eq!(analysis.fans, vec!["ann"]);
    assert_eq!(analysis.unfollowers, vec!["dan"]);
}

/// Pointing at the folder the export was extracted *into*, or at the
/// `connections` folder inside it, both work: the lists are found by name
/// wherever they sit.
#[test]
fn the_lists_are_found_wherever_the_folder_is_pointed() {
    let dir = folder(&[
        (
            "instagram-someone-2026-09-09-abc/connections/followers_and_following/followers_1.json",
            bare(&["ann"]),
        ),
        (
            "instagram-someone-2026-09-09-abc/connections/followers_and_following/following.json",
            wrapped("relationships_following", &["ann"]),
        ),
    ]);
    let (shape, export) = read_export(dir.path()).unwrap();
    assert_eq!(shape, Shape::Json);
    assert_eq!(export.followers.len(), 1);

    let inner = dir
        .path()
        .join("instagram-someone-2026-09-09-abc/connections");
    assert_eq!(read_export(&inner).unwrap().1.following.len(), 1);
}

/// A folder nested past the depth an export ever has is not searched.
#[test]
fn the_walk_stops_at_the_depth_an_export_has() {
    let too_deep = "a/b/c/d/e/f/g/followers_1.json";
    let dir = folder(&[(too_deep, bare(&["ann"]))]);
    let error = read_export(dir.path()).unwrap_err().to_string();
    assert!(error.contains("not an Instagram export"), "{error}");
}

/// HTML and JSON lists in one folder are two exports extracted on top of
/// each other, and reading both would merge two moments into one.
#[test]
fn two_forms_in_one_folder_are_refused() {
    let dir = folder(&[
        ("followers_1.html", followers_page(&["ann"])),
        (
            "following.json",
            wrapped("relationships_following", &["ann"]),
        ),
    ]);
    let error = read_export(dir.path()).unwrap_err().to_string();
    assert!(error.contains("both HTML and JSON"), "{error}");
}

#[test]
fn a_folder_that_is_not_an_export_says_so() {
    let dir = folder(&[("notes.txt", "hello".into()), ("photo.jpg", "".into())]);
    let error = read_export(dir.path()).unwrap_err().to_string();
    assert!(error.contains("not an Instagram export"), "{error}");
}

#[test]
fn a_folder_without_the_lists_says_where_they_should_be() {
    let dir = folder(&[("start_here.html", page("Start", ""))]);
    let error = read_export(dir.path()).unwrap_err().to_string();
    assert!(error.contains("followers_and_following"), "{error}");
}

#[test]
fn a_path_that_does_not_exist_is_reported_as_such() {
    let dir = tempfile::tempdir().unwrap();
    let error = read_export(&dir.path().join("missing.zip"))
        .unwrap_err()
        .to_string();
    assert!(error.contains("could not open"), "{error}");
}

#[cfg(feature = "dyi-zip")]
fn archive(files: &[(&str, String)]) -> tempfile::NamedTempFile {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    {
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options: zip::write::FileOptions<'_, '_, ()> =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, body) in files {
            writer.start_file(*name, options).unwrap();
            writer.write_all(body.as_bytes()).unwrap();
        }
        let bytes = writer.finish().unwrap().into_inner();
        file.write_all(&bytes).unwrap();
        file.flush().unwrap();
    }
    file
}

#[cfg(feature = "dyi-zip")]
#[test]
fn a_split_follower_list_is_read_as_one() {
    let zipped = archive(&[
        (
            "connections/followers_and_following/followers_1.json",
            bare(&["ann", "bob"]),
        ),
        (
            "connections/followers_and_following/followers_2.json",
            bare(&["cat"]),
        ),
        (
            "connections/followers_and_following/following.json",
            wrapped("relationships_following", &["bob", "dan"]),
        ),
    ]);

    let (shape, export) = read_export(zipped.path()).unwrap();
    assert_eq!(shape, Shape::Json);
    let mut followers: Vec<&String> = export.followers.iter().collect();
    followers.sort();
    assert_eq!(followers, ["ann", "bob", "cat"].iter().collect::<Vec<_>>());
    assert_eq!(export.following.len(), 2);

    let analysis = analyze(&export);
    assert_eq!(analysis.followers, 3);
    assert_eq!(analysis.following, 2);
    assert_eq!(analysis.friends, vec!["bob"]);
    assert_eq!(analysis.fans, vec!["ann", "cat"]);
    assert_eq!(analysis.unfollowers, vec!["dan"]);
}

/// The zip as Instagram builds it for the HTML form, with the pages that
/// sit next to the lists and must not be read as them.
#[cfg(feature = "dyi-zip")]
#[test]
fn an_html_archive_is_read_as_the_json_one_is() {
    let zipped = archive(&[
        ("start_here.html", page("Start", "")),
        (
            "connections/followers_and_following/followers_1.html",
            followers_page(&["ann", "bob"]),
        ),
        (
            "connections/followers_and_following/following.html",
            following_page(&["bob", "dan"]),
        ),
        (
            "connections/followers_and_following/pending_follow_requests.html",
            page("Pending", "<div><table><tr><td>eve</td></tr></table></div>"),
        ),
    ]);

    let (shape, export) = read_export(zipped.path()).unwrap();
    assert_eq!(shape, Shape::Html);
    let analysis = analyze(&export);
    assert_eq!(analysis.fans, vec!["ann"]);
    assert_eq!(analysis.friends, vec!["bob"]);
    assert_eq!(analysis.unfollowers, vec!["dan"]);
}

#[cfg(feature = "dyi-zip")]
#[test]
fn an_archive_without_the_lists_says_where_they_should_be() {
    let zipped = archive(&[("personal_information.json", "{}".into())]);
    let error = read_export(zipped.path()).unwrap_err().to_string();
    assert!(error.contains("followers_and_following"), "{error}");
}

#[cfg(feature = "dyi-zip")]
#[test]
fn a_file_that_is_not_an_archive_is_reported_as_such() {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    file.write_all(b"not a zip at all").unwrap();
    let error = read_export(file.path()).unwrap_err().to_string();
    assert!(error.contains("zip"), "{error}");
}

/// Without the `zip` crate the archive cannot be opened, and the message
/// has to name the way around it.
#[cfg(not(feature = "dyi-zip"))]
#[test]
fn a_build_without_zip_says_to_extract_the_archive() {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    file.write_all(b"PK").unwrap();
    let error = read_export(file.path()).unwrap_err().to_string();
    assert!(error.contains("extract"), "{error}");
}

/// The counts have to add up the same way the live commands' do.
#[test]
fn the_arithmetic_holds() {
    let export = Export {
        followers: ["a", "b", "c"].iter().map(|s| s.to_string()).collect(),
        following: ["b", "c", "d", "e"].iter().map(|s| s.to_string()).collect(),
    };
    let a = analyze(&export);
    assert_eq!(a.fans.len() + a.friends.len(), a.followers);
    assert_eq!(a.unfollowers.len() + a.friends.len(), a.following);
}
