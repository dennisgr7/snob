//! One fake Instagram, of invented people, served in the shapes the web app
//! is served in.
//!
//! **A [`World`] is the data, and everything served is read from it**: the
//! documents the tab loads, the app's own calls on them, the Relay queries,
//! the route definitions, the friendship lists, the REST reads the client
//! sends without a browser, and the pictures. A test changes the world and
//! every face of it agrees: the web app's ([`World::serve_web`]) and the one
//! the REST path reads ([`World::serve_rest`]).
//!
//! **The Relay endpoints are an oracle, written apart from `snob_ig::web`**,
//! so a form built wrong is refused here rather than agreed with: the fields
//! in the app's order, `av` the viewer's fbid, the tokens of the document the
//! form names, the module bitmaps the app sent, a `__req` that rises within
//! each document, the registry's `doc_id`, and the headers of each family.
//! Any violation is a 400 that says which.
//!
//! The documents' boot scripts stand in for the app: their calls carry
//! [`APP_HEADER`], so a test tells snob's requests from the app's by it, and
//! [`World::audit`] holds only snob's to the allowlist.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{Value, json};
use snob_ig::allowlist::{self, Family, Operation};
use snob_ig::client::page::{Method, PageRequest, Tab};
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

/// The header the app's calls carry here, and snob's never do.
pub const APP_HEADER: &str = "X-Test-App";

/// The CSRF token every document load sets.
pub const CSRF: &str = "set-by-the-page-load";

/// The claim the app's [`CLAIM_CALL`] is handed while it carries none yet.
pub const CLAIM: &str = "hmac.from-the-server";

/// The call the app makes after every signed-in document load, whose answer
/// alone hands out the claim (captures of 2026-11-13, 2026-11-14 and
/// 2026-11-21).
pub const CLAIM_CALL: &str = "/api/v1/web/fxcal/ig_sso_users/";

/// Whether the [`CLAIM_CALL`] carrying `sent` is handed [`CLAIM`]: while it
/// carries `0` or nothing, as on a session's first load; once it carries one
/// it is handed none.
pub fn hands_out_the_claim(sent: Option<&str>) -> bool {
    sent.is_none_or(|claim| claim == "0")
}

/// The device cookie a document load sets, unless the world is told
/// otherwise.
pub const DEVICE: &str = "datr=device-of-the-first-account";

/// The accounts every world starts with.
pub const ME: u64 = 42;
pub const SOMEONE: u64 = 9001;
pub const GHOST: u64 = 99;
/// `user0`'s pk; `userN` is `FIRST_USER + N`.
pub const FIRST_USER: u64 = 1000;
const USERS: u64 = 30;

/// The file Instagram serves as the default avatar, at every size and on
/// every route: the captures of 2026-11-13, 11-14 and 11-21 name no other.
const DEFAULT_AVATAR: &str = "t51.89012-19/573323465_1219825463302212_7278921664109726296_n.png";

/// The Facebook-side id of account `pk`, which Relay sends as `av`.
pub fn fbid(pk: u64) -> String {
    (17_841_400_000_000_000 + pk).to_string()
}

/// The `next_max_id` a followers list hands out for the page that starts at
/// `offset`: opaque, as Instagram's 90 characters of base64url are (the
/// capture of 2026-11-21), so nothing comes to read a number in it.
pub fn list_cursor(offset: usize) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(format!("an invented list cursor at {offset:08}"))
}

/// How far a following list's cursor runs ahead of the rows it served: its
/// first page of 12 handed out `15`, and each page after it 12 more (the
/// capture of 2026-11-21), so a cursor is a server's offset and never the
/// count of rows a reader received.
const FOLLOWING_CURSOR_AHEAD: usize = 3;

/// The `next_max_id` a following list hands out for the page that starts
/// at `offset`: a decimal number, as Instagram's are, which is not `offset`.
pub fn following_cursor(offset: usize) -> String {
    (offset + FOLLOWING_CURSOR_AHEAD).to_string()
}

/// The offset a cursor of `kind`'s list was made for.
fn offset_of(kind: &str, cursor: &str) -> Option<usize> {
    if kind == "following" {
        return cursor
            .parse::<usize>()
            .ok()?
            .checked_sub(FOLLOWING_CURSOR_AHEAD);
    }
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(cursor)
        .ok()?;
    String::from_utf8(bytes)
        .ok()?
        .strip_prefix("an invented list cursor at ")?
        .parse()
        .ok()
}

/// The most rows a list Instagram limits answers in its one page, whatever
/// `count` asked: 49 to a request for 12 on the capture of 2026-11-21.
pub const CAPPED_ROWS: usize = 49;

/// The per-load tokens a document served to `pk` carries.
pub fn lsd(pk: u64) -> String {
    format!("lsd{pk}")
}

pub fn relay_token(pk: u64) -> String {
    format!("relay:{pk}")
}

pub fn session_token(pk: u64) -> String {
    format!("session:{pk}")
}

/// The module bitmaps the app's calls carry, which snob copies.
pub const BITMAPS: [(&str, &str); 5] = [
    ("__dyn", "7xeUmwlE"),
    ("__csr", "gP4ll"),
    ("__hsdp", ""),
    ("__hblp", ""),
    ("__sjsp", "g4o"),
];

const REVISION: &str = "1000000001";
/// The device id a signed-in document hands out (`PolarisSiteData`), the
/// value of the `ig_did` cookie on Instagram.
pub const DEVICE_ID: &str = "0A1B2C3D-0000-4000-8000-00000000000F";
/// The pages of the home feed: the first, preloaded, and two more after it.
pub const FEED_PAGES: usize = 3;
const HASTE: &str = "20000.HYP:instagram_web_pkg.2.1...0";
const HSI: &str = "7000000000000000001";
const SPIN_B: &str = "trunk";
const DPR: &str = "1";
const CCG: &str = "EXCELLENT";

/// The Bloks version every document names.
pub fn bloks() -> String {
    "0123456789abcdef".repeat(4)
}

/// An operation the app sends that the registry does not hold.
pub const NOT_IN_THE_REGISTRY: &str = "PolarisInventedBadgeQuery";

/// The variables the app sends with its own profile query: the id, and a
/// flag of its own, invented, that snob can only have copied.
pub fn app_profile_variables(pk: u64) -> String {
    format!(r#"{{"id":"{pk}","a_flag_the_app_sends":true}}"#)
}

/// Where a video item's best `track` (`video` or `audio`) is on the fake
/// ([`World::give_video_stories_their_tracks`]), an MP4 as any other.
pub fn best_track(pk: &str, track: &str) -> String {
    format!("/media/{pk}-best-{track}.mp4")
}

/// One story, or one item of a highlight.
#[derive(Debug, Clone)]
pub struct Story {
    pub pk: String,
    pub taken_at: i64,
    pub video: bool,
}

/// What a viewer shows of a story beside its picture
/// ([`World::story_shows`]): nothing of it unless a test says so.
#[derive(Debug, Clone, Default)]
pub struct Shows {
    /// Its song: the title, and the artist.
    pub song: Option<(String, String)>,
    /// The account whose story it shares, which it mentions too.
    pub reshared_from: Option<String>,
    /// The accounts it tags.
    pub mentions: Vec<String>,
    /// What it was made with, as Instagram names it.
    pub made_with: Option<String>,
    /// A video's length in seconds, [`STORY_SECONDS`] when none is said.
    pub seconds: Option<f64>,
    /// A video with no sound.
    pub silent: bool,
}

/// How long a video story lasts when no test says ([`Shows::seconds`]).
pub const STORY_SECONDS: f64 = 10.0;

/// What a post says of itself beyond what every post of the world says
/// ([`World::post_shows`]), in its grid's or its tab's answer and in its
/// info alike: nothing of it unless a test says so.
#[derive(Debug, Clone, Default)]
pub struct PostShows {
    /// The name of the place it was taken at.
    pub location: Option<String>,
    /// The description of its picture, and of each item of a carousel.
    pub alt: Option<String>,
    /// How long its video, or each video of a carousel, lasts in seconds.
    pub seconds: Option<f64>,
    /// Whether its video, or each video of a carousel, has sound.
    pub sound: Option<bool>,
    /// How many comments it has, [`COMMENTS`] when none is said; a page of
    /// them holds [`COMMENTS_PER_PAGE`].
    pub comments: Option<u64>,
    /// Its comments are refused as a post's that is not shown, while its
    /// info is answered.
    pub comments_refused: bool,
    /// A carousel names people besides its owner: `user4` as its co-author,
    /// `user1` and `user5` tagged at places on its first item and `user6`
    /// with none, and `user7` on its second, each with their picture.
    pub people: bool,
}

/// One highlight under a bio, with its items.
#[derive(Debug, Clone)]
pub struct Highlight {
    /// The bare id; the tray spells it `highlight:<id>`.
    pub id: String,
    pub title: String,
    pub items: Vec<Story>,
}

/// One account.
#[derive(Debug, Clone)]
pub struct Person {
    pub pk: u64,
    pub username: String,
    pub full_name: String,
    /// What its profile says under the name.
    pub bio: String,
    pub private: bool,
    /// Whom it follows, in the order it followed them. Its followers are
    /// the people whose `following` names it.
    pub following: Vec<u64>,
    /// Whom it has asked to follow, and who has not answered.
    pub requested: Vec<u64>,
    pub highlights: Vec<Highlight>,
    pub stories: Vec<Story>,
    /// Whoever follows it has seen the stories it has up: its reel comes
    /// after those not seen in their trays, and says so.
    pub stories_seen: bool,
    /// It keeps the default avatar.
    pub anonymous_picture: bool,
    /// Its profile query names its full-size picture.
    pub full_size_picture: bool,
    pub posts: u64,
    /// How many posts it has published since those: each newer than every
    /// one before it, and **no post changes its pk as these arrive**, which
    /// is what lets a test come back another day ([`newer_post`]).
    pub newer: u64,
    /// The posts it pinned, each by its place in its grid counted from its
    /// newest (0): its grid serves them first, in this order, however old.
    pub pinned: Vec<u64>,
    /// The posts it deleted or archived, by their number in [`post_pk`]:
    /// gone from its grid and its count, so the older ones move up.
    pub deleted: Vec<u64>,
    /// How many posts each of its reels, tagged and reposts tabs holds,
    /// whatever its grid holds: none unless a test says so. The tagged
    /// posts and the reposts are other accounts' ([`tab_post`]).
    pub tab_posts: u64,
}

impl Person {
    fn named(pk: u64, username: &str) -> Self {
        Self {
            pk,
            username: username.into(),
            full_name: format!("Invented {username}"),
            bio: format!("the invented bio of {username}"),
            private: false,
            following: Vec::new(),
            requested: Vec::new(),
            highlights: Vec::new(),
            stories: Vec::new(),
            stories_seen: false,
            anonymous_picture: false,
            full_size_picture: true,
            posts: 3,
            newer: 0,
            pinned: Vec::new(),
            deleted: Vec::new(),
            tab_posts: 0,
        }
    }
}

/// Where the posts of a profile's tabs are numbered from in [`post_pk`],
/// each tab a hundred past the one before, so a post of a tab is told from
/// a post of the grid and its tab is read back from its pk.
const TAB_FROM: u64 = 600;

/// The tabs in the order their posts are numbered.
const TABS: [&str; 3] = ["reels", "tagged", "reposts"];

/// How many posts the reels tab's first page holds (`ProfileReels`).
const REELS_FIRST_PAGE: u64 = 12;

/// One document served: whom to, and the per-load values it carried.
#[derive(Debug, Clone)]
struct Load {
    viewer: u64,
    session: String,
    spin_t: u64,
}

/// A document as the World renders it.
#[derive(Debug, Clone)]
pub struct Rendered {
    pub status: u16,
    pub html: String,
    /// The app's calls as the document boots: where each is posted, and its
    /// form. The boot script sends them; a tab with no browser takes them in
    /// as its listener would.
    pub forms: Vec<(String, String)>,
}

#[derive(Debug)]
struct State {
    people: BTreeMap<u64, Person>,
    loads: Vec<Load>,
    /// The highest `__req` seen within each document, by its web session id.
    reqs: HashMap<String, u32>,
    repeat_every: Option<usize>,
    refused: HashSet<String>,
    route_errors: HashSet<String>,
    /// The accounts that block the viewer, by pk: shown to it as nobody's,
    /// and to anybody signed out as they are.
    blocking: HashSet<u64>,
    device_cookie: Option<String>,
    app_calls_missing: bool,
    profile_queries: Vec<String>,
    search_surfaces: Vec<Option<String>>,
    later_claims: Vec<String>,
    /// Whether the app's boot sends a REST POST with its REST token.
    app_rest_posts: bool,
    /// The route of each navigation snob sent, in order.
    navigations: Vec<String>,
    /// The `user_ids` of each `show_many` snob sent, in order.
    statuses: Vec<String>,
    /// The lists Instagram limits, by account and `followers` or
    /// `following` ([`World::cap_list`]).
    capped: HashSet<(u64, &'static str)>,
    /// How long each list page takes to answer ([`World::slow_lists`]).
    slow_lists: Option<std::time::Duration>,
    /// Whether the likers dialog's query is no longer served
    /// ([`World::retire_the_likers_query`]).
    likers_query_retired: bool,
    /// Whether a video item of a Relay viewer carries its tracks
    /// ([`World::give_video_stories_their_tracks`]).
    story_tracks: bool,
    /// What a viewer shows of a story, by the story's pk
    /// ([`World::story_shows`]).
    story_shows: HashMap<String, Shows>,
    /// What a post says of itself, by its pk ([`World::post_shows`]).
    post_shows: HashMap<u64, PostShows>,
    /// The path of each read of a post asked ([`World::post_reads`]).
    post_reads: Vec<String>,
    /// The reels feed's calls answered ([`World::clips_calls`]).
    clips: crate::clips::Clips,
    /// A post's writes answered ([`World::post_writes`]).
    posts: crate::posts::Posts,
    /// A story's likes answered ([`World::story_writes`]).
    stories: crate::stories::StoryLikes,
    base: String,
}

/// The fake Instagram's data, shared by everything that serves it.
#[derive(Debug, Clone)]
pub struct World(Arc<Mutex<State>>);

impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}

impl World {
    /// `me` (42), `someone` (9001), the private `ghost` (99) and `user0` to
    /// `user29`:
    ///
    /// - `me` follows `user0`..`user9`, and is followed by `someone`,
    ///   `user0`..`user4` and `user10`..`user14`;
    /// - `someone` follows `me` and `user0`..`user9`, is followed by
    ///   `user0`..`user24`, has two stories up and two highlights;
    /// - `ghost` follows `user0` and is followed by `user0`..`user2`;
    /// - `user0` has a story up, and `user29` keeps the default avatar.
    pub fn new() -> Self {
        let mut people = BTreeMap::new();
        let mut me = Person::named(ME, "me");
        me.following = (0..10).map(|n| FIRST_USER + n).collect();
        let mut someone = Person::named(SOMEONE, "someone");
        someone.following = std::iter::once(ME)
            .chain((0..10).map(|n| FIRST_USER + n))
            .collect();
        someone.stories = vec![
            story("3000000000000000001", 0),
            story("3000000000000000002", 1),
        ];
        someone.highlights = vec![
            Highlight {
                id: "17900000000000001".into(),
                title: "Trips".into(),
                items: vec![
                    story("3100000000000000001", 10),
                    story("3100000000000000002", 11),
                ],
            },
            Highlight {
                id: "17900000000000002".into(),
                title: "Food".into(),
                items: vec![story("3100000000000000003", 12)],
            },
        ];
        let mut ghost = Person::named(GHOST, "ghost");
        ghost.private = true;
        ghost.following = vec![FIRST_USER];
        people.insert(ME, me);
        people.insert(SOMEONE, someone);
        people.insert(GHOST, ghost);
        for n in 0..USERS {
            let pk = FIRST_USER + n;
            let mut user = Person::named(pk, &format!("user{n}"));
            if n < 25 {
                user.following.push(SOMEONE);
            }
            if n < 5 || (10..15).contains(&n) {
                user.following.push(ME);
            }
            if n < 3 {
                user.following.push(GHOST);
            }
            if n == 0 {
                user.stories = vec![story("3000000000000000100", 2)];
            }
            user.anonymous_picture = n == USERS - 1;
            people.insert(pk, user);
        }
        Self(Arc::new(Mutex::new(State {
            people,
            loads: Vec::new(),
            reqs: HashMap::new(),
            repeat_every: None,
            refused: HashSet::new(),
            route_errors: HashSet::new(),
            blocking: HashSet::new(),
            device_cookie: Some(DEVICE.into()),
            app_calls_missing: false,
            profile_queries: Vec::new(),
            search_surfaces: Vec::new(),
            later_claims: Vec::new(),
            app_rest_posts: false,
            navigations: Vec::new(),
            statuses: Vec::new(),
            capped: HashSet::new(),
            slow_lists: None,
            likers_query_retired: false,
            story_tracks: false,
            story_shows: HashMap::new(),
            post_shows: HashMap::new(),
            post_reads: Vec::new(),
            clips: crate::clips::Clips::default(),
            posts: crate::posts::Posts::default(),
            stories: crate::stories::StoryLikes::default(),
            base: String::new(),
        })))
    }

    /// The world the website's video is recorded on (`web/video/`): the
    /// same people as [`World::new`], under names a visitor can read, and
    /// with lists that cross into something worth showing. **Every name is
    /// invented**, as in every other world; the website never shows a real
    /// account.
    ///
    /// - `you` (`me`) follows `lena.frames` (`someone`) and `user0` to
    ///   `user23`, and is followed by `lena.frames`, `user0` to `user9` and
    ///   `user24` to `user29`: fourteen accounts do not follow it back;
    /// - `lena.frames` has two stories up, taken in the last hours, and
    ///   three highlights.
    pub fn for_the_website() -> Self {
        const NAMES: [(&str, &str, &str); USERS as usize] = [
            ("nora.wilde", "Nora Wilde", "trail runner, slow mornings"),
            ("theo.marsh", "Theo Marsh", "architecture student"),
            ("ines.paints", "Ines Calder", "watercolors and walls"),
            ("kofi.runs", "Kofi Mensah", "5k before coffee"),
            ("juno.bakes", "Juno Park", "sourdough, mostly"),
            ("arlo.climbs", "Arlo Brandt", "bouldering, badly"),
            ("mira.sound", "Mira Okafor", "sound design for small films"),
            ("sol.and.salt", "Sol Reyes", "cooking by the sea"),
            ("hugo.frames", "Hugo Lind", "35mm and patience"),
            ("ada.codes", "Ada Moreau", "writes software, reads poems"),
            ("felix.vinyl", "Felix Grant", "records, never playlists"),
            ("rosa.trails", "Rosa Ventura", "maps and long walks"),
            ("milo.moves", "Milo Hart", "dancer, sometimes teacher"),
            (
                "yuki.ink",
                "Yuki Tanaka",
                "tattoo artist, books open in May",
            ),
            ("leo.daily", "Leo Fontaine", "one photo a day since 2019"),
            ("zara.wears", "Zara Malik", "thrifted, mostly"),
            ("omar.cooks", "Omar Haddad", "recipes from my grandmother"),
            ("ivy.greens", "Ivy Collins", "too many houseplants"),
            ("bruno.surfs", "Bruno Costa", "cold water, warm coffee"),
            ("nina.plants", "Nina Petrova", "botanist in training"),
            ("cass.lifts", "Cass Doyle", "coach, early riser"),
            ("remy.reads", "Remy Laurent", "a book a week"),
            ("tess.travels", "Tess Morgan", "slow travel, fast trains"),
            ("dex.drums", "Dex Ortega", "drummer in two bands"),
            ("lou.sketches", "Lou Bennett", "a sketchbook a month"),
            ("kai.waves", "Kai Nakamura", "surf photos"),
            ("elsa.knits", "Elsa Berg", "patterns and yarn"),
            ("rafa.films", "Rafa Duarte", "short films, long takes"),
            ("gwen.grows", "Gwen Holt", "vegetables, slowly"),
            ("pip.avery", "Pip Avery", ""),
        ];
        // Stories are up for a day, so the two on show were taken hours
        // before the recording, whenever it is made.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
        let world = Self::new();
        world.person(ME, |me| {
            me.username = "you".into();
            me.full_name = "You".into();
            me.bio = "the account snob signs in as".into();
            me.following = std::iter::once(SOMEONE)
                .chain((0..24).map(|n| FIRST_USER + n))
                .collect();
        });
        world.person(SOMEONE, |lena| {
            lena.username = "lena.frames".into();
            lena.full_name = "Lena Hart".into();
            lena.bio = "photographer, mostly coffee".into();
            lena.posts = 128;
            lena.stories = vec![
                Story {
                    pk: "3200000000000000001".into(),
                    taken_at: now - 5 * 3600,
                    video: false,
                },
                Story {
                    pk: "3200000000000000002".into(),
                    taken_at: now - 2 * 3600,
                    video: true,
                },
            ];
            lena.highlights = vec![
                Highlight {
                    id: "17900000000000011".into(),
                    title: "Lisbon".into(),
                    items: vec![
                        story("3300000000000000001", 10),
                        story("3300000000000000002", 11),
                    ],
                },
                Highlight {
                    id: "17900000000000012".into(),
                    title: "35mm".into(),
                    items: vec![
                        story("3300000000000000003", 12),
                        story("3300000000000000004", 13),
                        story("3300000000000000005", 14),
                    ],
                },
                Highlight {
                    id: "17900000000000013".into(),
                    title: "Coffee".into(),
                    items: vec![story("3300000000000000006", 15)],
                },
            ];
        });
        for (n, (username, full_name, bio)) in (0..USERS).zip(NAMES) {
            world.person(FIRST_USER + n, |user| {
                user.username = username.into();
                user.full_name = full_name.into();
                user.bio = bio.into();
                user.following.retain(|pk| *pk != ME);
                // Everyone but the fourteen `you` follows and is not
                // followed back by.
                if !(10..24).contains(&n) {
                    user.following.push(ME);
                }
            });
        }
        world
    }

    /// The app also sends the activity's REST POST with its REST token as
    /// each document boots, as it does where a person opens the activity.
    /// Off by default: the [`CLAIM_CALL`] of every document carries the
    /// token already.
    pub fn app_rest_posts(&self, sends: bool) {
        self.state().app_rest_posts = sends;
    }

    /// Every call of the reels feed answered, snob's and the app's, in order.
    pub fn clips_calls(&self) -> Vec<crate::clips::ClipsCall> {
        self.state().clips.calls.clone()
    }

    /// Every play report answered, snob's and the app's, in order.
    pub fn play_reports(&self) -> Vec<crate::clips::PlayReport> {
        self.state().clips.reports.clone()
    }

    /// Whether a play report is answered with a throttle, Instagram's
    /// "wait a few minutes", once judged and kept.
    pub fn push_back_on_play_reports(&self, push_back: bool) {
        self.state().clips.push_back_on_reports = push_back;
    }

    /// Every like and unlike answered, snob's and the app's, in order.
    pub fn likes(&self) -> Vec<crate::clips::Like> {
        self.state().clips.likes.clone()
    }

    /// Every post's like, save, repost and their undoing answered, snob's
    /// and the app's, in order.
    pub fn post_writes(&self) -> Vec<crate::posts::PostWrite> {
        self.state().posts.writes.clone()
    }

    /// Whether the post of pk `pk` is liked and saved, as the fake keeps it.
    pub fn post_is(&self, pk: u64) -> (bool, bool) {
        let state = self.state();
        (
            state.posts.liked.contains(&pk),
            state.posts.saved.contains(&pk),
        )
    }

    /// Every story's like and its undo answered, in order.
    pub fn story_writes(&self) -> Vec<crate::stories::StoryWrite> {
        self.state().stories.writes.clone()
    }

    /// Every story's seen answered, in order.
    pub fn story_seens(&self) -> Vec<crate::stories::StorySeenSent> {
        self.state().stories.seens.clone()
    }

    /// Every story video's play report answered, in order.
    pub fn story_reports(&self) -> Vec<crate::clips::PlayReport> {
        self.state().stories.reports.clone()
    }

    /// Whether the story of pk `pk` is liked, as the fake keeps it.
    pub fn story_is_liked(&self, pk: &str) -> bool {
        self.state().stories.liked.contains(pk)
    }

    /// Whether the post of pk `pk` is reposted, as the fake keeps it.
    pub fn is_reposted(&self, pk: u64) -> bool {
        self.state().posts.reposted.contains(&pk)
    }

    /// Whether a post's write is answered with a throttle, once judged and
    /// kept.
    pub fn push_back_on_post_writes(&self, push_back: bool) {
        self.state().posts.push_back = push_back;
    }

    /// Whether the reel of pk `pk` is liked, as the fake keeps it.
    pub fn is_liked(&self, pk: u64) -> bool {
        self.state().clips.liked.contains(&pk)
    }

    /// Takes back every like the fake keeps, as if none had been made.
    pub fn forget_likes(&self) {
        self.state().clips.liked.clear();
    }

    /// Serves the `n`th reel of the feed as a post (`product_type` `feed`),
    /// its document's seed included: what a like must not be made to.
    pub fn serve_as_a_post(&self, n: usize) {
        self.state().clips.posts.insert(n);
    }

    /// How long the reels feed's first page is held back, once judged and
    /// kept; `None` answers at once.
    pub fn hold_clips(&self, wait: Option<std::time::Duration>) {
        self.state().clips.clips_waits = wait;
    }

    /// How long a like's or an unlike's answer is held back, once judged
    /// and kept; `None` answers at once.
    pub fn hold_likes(&self, wait: Option<std::time::Duration>) {
        self.state().clips.like_waits = wait;
    }

    /// Whether a like or an unlike is answered with a throttle, once judged
    /// and kept.
    pub fn push_back_on_likes(&self, push_back: bool) {
        self.state().clips.push_back_on_likes = push_back;
    }

    /// Every comment call of a reel answered, in order.
    pub fn comment_calls(&self) -> Vec<crate::clips::CommentCall> {
        self.state().clips.comments.calls.clone()
    }

    /// Whether a reel's comment call is answered with a throttle, once
    /// judged and kept.
    pub fn push_back_on_comments(&self, push_back: bool) {
        self.state().clips.comments.push_back = push_back;
    }

    /// The path of each read of a post asked, in order: its info, a page
    /// of its comments, a thread of replies or its likers, whether it was
    /// answered or refused.
    pub fn post_reads(&self) -> Vec<String> {
        self.state().post_reads.clone()
    }

    /// The route of each navigation snob sent, in order.
    pub fn navigations(&self) -> Vec<String> {
        self.state().navigations.clone()
    }

    /// The `user_ids` of each `show_many` snob sent, in order.
    pub fn statuses(&self) -> Vec<String> {
        self.state().statuses.clone()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Changes `pk`'s account, adding it first when there is none.
    pub fn person(&self, pk: u64, change: impl FnOnce(&mut Person)) {
        let mut state = self.state();
        let person = state
            .people
            .entry(pk)
            .or_insert_with(|| Person::named(pk, &format!("user{pk}")));
        change(person);
    }

    /// Every `n`-th row of a list page after the first repeats an account an
    /// earlier page listed, as Instagram's lists do.
    pub fn repeat_every(&self, n: Option<usize>) {
        self.state().repeat_every = n;
    }

    /// Instagram shows only part of `pk`'s list of `kind` (`followers` or
    /// `following`), as it did another account's followers on the capture
    /// of 2026-11-21: one page of up to [`CAPPED_ROWS`] rows whatever
    /// `count` asks, its flag `true`, `has_more` false and no cursor.
    pub fn cap_list(&self, pk: u64, kind: &'static str) {
        self.state().capped.insert((pk, kind));
    }

    /// `pk`'s list of `kind` shown whole again ([`World::cap_list`]).
    pub fn uncap_list(&self, pk: u64, kind: &'static str) {
        self.state().capped.remove(&(pk, kind));
    }

    /// Every list page answers `after` it is asked, or at once with `None`:
    /// a walk still going when it is looked at, or stopped half-way.
    pub fn slow_lists(&self, after: Option<std::time::Duration>) {
        self.state().slow_lists = after;
    }

    /// The likers dialog's query answered as a query Instagram no longer
    /// serves: a 200 whose `errors` say so, with no `data`. The REST likers
    /// read still answers.
    pub fn retire_the_likers_query(&self) {
        self.state().likers_query_retired = true;
    }

    /// Every video item the gallery and the viewers answer carries a
    /// `video_dash_manifest`, a 1080-wide video track and a sound track at
    /// [`best_track`]'s addresses, as every video item of the viewers'
    /// answers did on 2026-11-21. Off unless asked, so that a video saved
    /// with an ffmpeg on the machine stays the one file it was.
    pub fn give_video_stories_their_tracks(&self) {
        self.state().story_tracks = true;
    }

    /// What a viewer shows of the story or the highlight's item `pk` beside
    /// its picture, as the Relay viewers' items say it: its song, whose
    /// story it shares, whom it tags, what it was made with, and a video's
    /// length and whether it has sound.
    pub fn story_shows(&self, pk: &str, shows: Shows) {
        self.state().story_shows.insert(pk.into(), shows);
    }

    /// What the post `media` says of itself beyond what every post says
    /// ([`PostShows`]): a post of a grid ([`post_pk`]) or of a tab
    /// ([`tab_post_pk`]), as its grid, its tab, its info and its comments
    /// answer it.
    pub fn post_shows(&self, media: u64, shows: PostShows) {
        self.state().post_shows.insert(media, shows);
    }

    /// A session Instagram no longer takes: its documents are logged out,
    /// and its API calls answer `login_required`.
    pub fn refuse(&self, sessionid: &str) {
        self.state().refused.insert(sessionid.into());
    }

    /// A name whose route definition answers with an error.
    pub fn route_error(&self, name: &str) {
        self.state().route_errors.insert(name.to_ascii_lowercase());
    }

    /// An account that blocks the viewer: signed in, its route definition is
    /// a bare `{"error": true}` and its document Instagram's error page, as
    /// a name nobody owns is served (capture of 2026-12-07); signed out, its
    /// document is its profile's.
    pub fn blocks_the_viewer(&self, pk: u64) {
        self.state().blocking.insert(pk);
    }

    /// The device cookie a document load sets, or none.
    pub fn device_cookie(&self, cookie: Option<&str>) {
        self.state().device_cookie = cookie.map(str::to_string);
    }

    /// Whether the app on a tab with no browser makes no calls at all.
    pub fn app_calls_missing(&self, missing: bool) {
        self.state().app_calls_missing = missing;
    }

    pub fn is_app_calls_missing(&self) -> bool {
        self.state().app_calls_missing
    }

    /// The variables of each profile query snob sent, in order.
    pub fn profile_queries(&self) -> Vec<String> {
        self.state().profile_queries.clone()
    }

    /// The `search_surface` of each followers page asked, in order.
    pub fn search_surfaces(&self) -> Vec<Option<String>> {
        self.state().search_surfaces.clone()
    }

    /// The claim each list page after a first one carried, in order.
    pub fn later_claims(&self) -> Vec<String> {
        self.state().later_claims.clone()
    }

    /// The account of `pk`: a known one, or any other as `user<pk>`.
    pub fn account(&self, pk: u64) -> Person {
        self.state().account(pk)
    }

    /// The pk of the account called `name`, in any case.
    pub fn pk_named(&self, name: &str) -> Option<u64> {
        self.state().named(name).map(|p| p.pk)
    }

    /// Who the session `sessionid` is, when Instagram takes it.
    pub fn viewer_of(&self, sessionid: &str) -> Option<u64> {
        self.state().viewer_of(sessionid)
    }

    /// The home document served to `viewer`, `None` for a logged-out one,
    /// running `extra_script` after the app's own.
    pub fn document(&self, viewer: Option<u64>, extra_script: &str) -> String {
        self.render(viewer, "/", extra_script).html
    }

    /// The document at `path`, `/` or `/<name>/`, served to `viewer`.
    pub fn render(&self, viewer: Option<u64>, path: &str, extra_script: &str) -> Rendered {
        let mut state = self.state();
        state.render(viewer, path, extra_script)
    }

    /// A document answer, per the `Cookie` it is asked with, running
    /// `extra_script` after the app's own. With the world's device cookie
    /// when `device` says so.
    pub fn page(&self, extra_script: &str) -> WorldPage {
        WorldPage {
            world: self.clone(),
            script: extra_script.into(),
            device: true,
        }
    }

    /// The friendship lists, as served.
    pub fn lists(&self) -> impl Respond + use<> {
        Lists(self.clone())
    }

    /// The document `request` asks for, as served.
    pub fn document_answer(
        &self,
        request: &Request,
        extra_script: &str,
        device: bool,
    ) -> ResponseTemplate {
        let viewer = self.viewer_of_request(request);
        let mut state = self.state();
        let rendered = state.render(viewer, request.url.path(), extra_script);
        let mut answer = ResponseTemplate::new(rendered.status)
            .append_header("Set-Cookie", format!("csrftoken={CSRF}; Path=/"))
            .set_body_raw(rendered.html, "text/html");
        if device && let Some(cookie) = &state.device_cookie {
            answer = answer.append_header("Set-Cookie", format!("{cookie}; Path=/"));
        }
        answer
    }

    fn viewer_of_request(&self, request: &Request) -> Option<u64> {
        let sessionid = cookie(request, "sessionid")?;
        self.viewer_of(&sessionid)
    }

    /// Serves the world: documents, the Relay oracle, route definitions,
    /// lists, the REST reads, and pictures.
    pub async fn serve_web(&self) -> MockServer {
        let server = MockServer::start().await;
        self.state().base = server.uri();
        Mock::given(method("GET"))
            .and(path_regex(r"^/([A-Za-z0-9._]+/)?$"))
            .respond_with(self.page(""))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path_regex(r"^/reels/[A-Za-z0-9_-]+/$"))
            .respond_with(self.page(""))
            .mount(&server)
            .await;
        for posted in ["/api/graphql", "/graphql/query"] {
            Mock::given(method("POST"))
                .and(path(posted))
                .respond_with(Oracle(self.clone()))
                .mount(&server)
                .await;
        }
        Mock::given(method("POST"))
            .and(path("/ajax/bulk-route-definitions/"))
            .respond_with(Routes(self.clone()))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/ajax/navigation/"))
            .respond_with(Navigations(self.clone()))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path(snob_ig::web::UNIFIED_CVC))
            .respond_with(Reports(self.clone()))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/v1/friendships/show_many/"))
            .respond_with(Statuses(self.clone()))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path(CLAIM_CALL))
            .respond_with(Claims(self.clone()))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path_regex(
                r"^/api/v1/friendships/\d+/(followers|following|mutual_followers)/$",
            ))
            .respond_with(Lists(self.clone()))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path_regex(
                r"^/api/v1/(users/\d+/info|users/web_profile_info|highlights/\d+/highlights_tray|feed/reels_media)/$",
            ))
            .respond_with(Legacy(self.clone()))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path_regex(
                r"^/api/v1/media/\d+/((info|comments|likers)|comments/\d+/child_comments)/$",
            ))
            .respond_with(Posts(self.clone()))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path_regex(r"^/media/.*\.mp4$"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_raw(b"\0\0\0\x18ftypmp42 invented".to_vec(), "video/mp4"),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path_regex(r"^/media/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_raw(b"\xff\xd8\xff\xe0 invented".to_vec(), "image/jpeg"),
            )
            .mount(&server)
            .await;
        server
    }

    /// Serves the same world in the REST shapes the client sends without a
    /// browser (`SNOB_NO_BROWSER`, the sandbox): the lists, `count=1` among
    /// them, `users/{pk}/info` and `web_profile_info`, `highlights_tray` and
    /// `reels_media`, the profile document a write reads its tokens from and
    /// the write itself, and the pictures. For the parity test only: what one
    /// command shows through each face is what the two paths are compared
    /// on. A Relay read or a route call here is refused, since the REST path
    /// sends none.
    pub async fn serve_rest(&self) -> MockServer {
        let server = MockServer::start().await;
        self.state().base = server.uri();
        Mock::given(method("GET"))
            .and(path_regex(r"^/([A-Za-z0-9._]+/)?$"))
            .respond_with(self.page(""))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/graphql"))
            .respond_with(RestWrites(self.clone()))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path_regex(
                r"^/api/v1/friendships/\d+/(followers|following|mutual_followers)/$",
            ))
            .respond_with(Lists(self.clone()))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path_regex(
                r"^/api/v1/(users/\d+/info|users/web_profile_info|highlights/\d+/highlights_tray|feed/reels_media)/$",
            ))
            .respond_with(Legacy(self.clone()))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path_regex(r"^/media/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_raw(b"\xff\xd8\xff\xe0 invented".to_vec(), "image/jpeg"),
            )
            .mount(&server)
            .await;
        server
    }

    /// What was wrong with the requests `server` received from snob: each
    /// one the allowlist refuses (a navigation to one of the app's screens
    /// among them), and each whose path is `retired`. A retired path is
    /// written with `*` for one segment, as `/api/v1/users/*/info/`. The
    /// app's own calls are not snob's and are left out, and so are the
    /// pictures, which the media client downloads with no page, and what a
    /// browser loads by itself for a document, such as its icon (a `no-cors`
    /// GET). Both are GETs: a POST is judged whatever its path and fetch
    /// mode, so a beacon (`no-cors` too) is never left out.
    pub async fn audit(&self, server: &MockServer, retired: &[&str]) -> Vec<String> {
        let mut found = Vec::new();
        for request in server.received_requests().await.unwrap_or_default() {
            let get = request.method.as_str() == "GET";
            if is_the_apps(&request)
                || (get && request.url.path().starts_with("/media/"))
                || (get && header(&request, "sec-fetch-mode") == Some("no-cors"))
            {
                continue;
            }
            let path = request.url.path().to_string();
            let method = match request.method.as_str() {
                "GET" => Method::Get,
                "POST" => Method::Post,
                other => {
                    found.push(format!("{other} {path}"));
                    continue;
                }
            };
            let page = PageRequest {
                method,
                url: request.url.to_string(),
                headers: request
                    .headers
                    .iter()
                    .filter_map(|(n, v)| Some((n.to_string(), v.to_str().ok()?.to_string())))
                    .collect(),
                referrer: header(&request, "referer").unwrap_or_default().into(),
                body: (!request.body.is_empty())
                    .then(|| String::from_utf8_lossy(&request.body).into_owned()),
                navigate: header(&request, "sec-fetch-mode") == Some("navigate"),
                cap: 0,
                timeout_ms: 0,
            };
            // The fake cannot tell the tabs apart: a call the account's tab
            // may not send passes as the reels or the home tab's when that
            // tab may.
            let found_none = allowlist::Rediscovered::default();
            if let Some(what) = allowlist::refused(&page)
                && [Tab::Reels, Tab::Home]
                    .into_iter()
                    .all(|tab| allowlist::refused_from(tab, &page, &found_none).is_some())
            {
                found.push(format!("refused: {what}"));
            }
            if retired.iter().any(|r| matches_path(r, &path)) {
                found.push(format!("retired: {} {path}", request.method));
            }
        }
        found
    }
}

/// A story taken `minutes` after an invented moment.
fn story(pk: &str, minutes: i64) -> Story {
    Story {
        pk: pk.into(),
        taken_at: 1_790_000_000 + minutes * 60,
        video: false,
    }
}

impl State {
    fn account(&self, pk: u64) -> Person {
        self.people
            .get(&pk)
            .cloned()
            .unwrap_or_else(|| Person::named(pk, &format!("user{pk}")))
    }

    fn named(&self, name: &str) -> Option<&Person> {
        self.people
            .values()
            .find(|p| p.username.eq_ignore_ascii_case(name))
    }

    fn follows(&self, who: u64, whom: u64) -> bool {
        self.people
            .get(&who)
            .is_some_and(|p| p.following.contains(&whom))
    }

    fn requested(&self, who: u64, whom: u64) -> bool {
        self.people
            .get(&who)
            .is_some_and(|p| p.requested.contains(&whom))
    }

    fn followers(&self, pk: u64) -> Vec<u64> {
        self.people
            .values()
            .filter(|p| p.following.contains(&pk))
            .map(|p| p.pk)
            .collect()
    }

    fn following(&self, pk: u64) -> Vec<u64> {
        self.people
            .get(&pk)
            .map(|p| p.following.clone())
            .unwrap_or_default()
    }

    fn viewer_of(&self, sessionid: &str) -> Option<u64> {
        let decoded = sessionid.replace("%3A", ":").replace("%3a", ":");
        if self.refused.contains(sessionid) || self.refused.contains(&decoded) {
            return None;
        }
        decoded.split(':').next()?.parse().ok()
    }

    /// Whether `viewer` may see `pk`'s lists and reels.
    fn may_see(&self, viewer: u64, pk: u64) -> bool {
        viewer == pk || !self.account(pk).private || self.follows(viewer, pk)
    }

    fn render(&mut self, viewer: Option<u64>, path: &str, extra_script: &str) -> Rendered {
        let n = self.loads.len() as u64 + 1;
        let spin_t = 1_790_000_000 + n;
        let Some(viewer) = viewer else {
            // A profile's document names it to anybody signed out, as the
            // web's did (2026-12-07), and a name nobody owns is the error page.
            let name = path.trim_matches('/');
            let between = match self.named(name) {
                _ if name.is_empty() => String::new(),
                Some(person) => format!(
                    r#"<script type="application/json">{{"require":[["RouteDefinition",null,null,[{{"canonicalRouteName":"comet.igweb.PolarisLoggedOutDesktopWWWProfileRoute"}}]]]}}</script><script type="application/json">{{"require":[["RouteProps",null,null,[{{"props":{{"id":"{}"}}}}]]]}}</script>"#,
                    person.pk
                ),
                None => ERROR_PAGE.to_string(),
            };
            return Rendered {
                status: 200,
                html: shaped(None, spin_t, &between, extra_script),
                forms: Vec::new(),
            };
        };
        let session = format!("web{viewer}:tab{n}:load{n}");
        self.loads.push(Load {
            viewer,
            session: session.clone(),
            spin_t,
        });
        let load = self.loads.last().expect("just pushed").clone();
        let name = path.trim_matches('/');
        let reels = crate::clips::document(path, |n| self.clip_item(n));
        let profile = (!name.is_empty() && reels.is_none()).then(|| {
            self.named(name)
                .map(|p| p.pk)
                .filter(|pk| !self.blocking.contains(pk))
        });
        let hover = Operation::HoverCard;
        let mut forms = vec![
            (
                hover.path().to_string(),
                relay_form(
                    &load,
                    hover.friendly_name(),
                    hover.doc_id(),
                    &format!(r#"{{"userID":"{viewer}"}}"#),
                    1,
                ),
            ),
            (
                "/ajax/bulk-route-definitions/".to_string(),
                routes_form(&load, 2),
            ),
            (
                "/api/graphql".to_string(),
                relay_form(&load, NOT_IN_THE_REGISTRY, "1000000000000009", "{}", 3),
            ),
            (CLAIM_CALL.to_string(), claim_call_form(viewer)),
        ];
        if self.app_rest_posts {
            forms.push(("/api/v1/news/inbox/".to_string(), rest_post_form(viewer)));
        }
        let mut extra_json = String::new();
        let mut status = 200;
        // A cold reels document: its preloads, and its app paging the feed
        // at once, naming its first reel, as the web's did (2026-11-22).
        if let Some((preloads, apps_page)) = reels {
            let operation = Operation::ClipsHomePage;
            forms.push((
                operation.path().to_string(),
                relay_form(
                    &load,
                    operation.friendly_name(),
                    operation.doc_id(),
                    &apps_page,
                    4,
                ),
            ));
            // And its play report of the reel it opens on, as the web's
            // player would send once it started.
            let opens_on = path
                .strip_prefix("/reels/")
                .and_then(|rest| rest.strip_suffix('/'))
                .and_then(crate::clips::reel_of_code)
                .unwrap_or(0);
            forms.push((
                snob_ig::web::UNIFIED_CVC.to_string(),
                report_form(
                    &load,
                    &crate::clips::report_d(opens_on, "f00000000000000ad"),
                    5,
                ),
            ));
            let boot = boot_script(viewer, &load.session, &forms);
            let html = shaped(
                Some((
                    &self.account(viewer),
                    self.picture(viewer, "small"),
                    self.picture(viewer, "hd"),
                )),
                spin_t,
                &format!("{preloads}<script>{boot}</script>"),
                extra_script,
            );
            return Rendered {
                status,
                html,
                forms,
            };
        }
        match profile {
            None => {
                // The reels not seen first, as every tray of the captures of
                // 2026-11-13, 2026-11-14 and 2026-11-21 lists them, each
                // saying when its newest story was taken and when one was
                // last seen (0 for never).
                let mut tray: Vec<(bool, Value)> = self
                    .following(viewer)
                    .into_iter()
                    .filter(|pk| !self.account(*pk).stories.is_empty())
                    .map(|pk| {
                        let person = self.account(pk);
                        let latest = person.stories.iter().map(|s| s.taken_at).max();
                        let seen = if person.stories_seen { latest } else { Some(0) };
                        (
                            person.stories_seen,
                            json!({
                                "id": pk.to_string(),
                                "reel_type": "user_reel",
                                "latest_reel_media": latest,
                                "seen": seen,
                                "expiring_at": latest.map(|at| at + 86_400),
                                "muted": false,
                                "has_besties_media": false,
                                "user": {
                                    "pk": pk.to_string(),
                                    "id": pk.to_string(),
                                    "username": person.username,
                                    "profile_pic_url": self.picture(pk, "small"),
                                    "hd_profile_pic_url_info": { "url": self.picture(pk, "hd") },
                                },
                            }),
                        )
                    })
                    .collect();
                tray.sort_by_key(|(seen, _)| *seen);
                let tray: Vec<Value> = tray
                    .into_iter()
                    .enumerate()
                    .map(|(place, (_, mut reel))| {
                        reel["ranked_position"] = json!(place + 1);
                        reel
                    })
                    .collect();
                extra_json = format!(
                    r#"<script type="application/json">{{"require":[["RelayPrefetchedStreamCache","next",[],["adp_PolarisStoriesV3TrayContainerQueryRelayPreloader",{{"__bbox":{{"complete":true,"result":{{"data":{{"xdt_api__v1__feed__reels_tray":{}}}}}}}}}]]]}}</script><script type="application/json">{{"require":[["RelayPrefetchedStreamCache","next",[],["adp_PolarisFeedTimelineRootV2QueryRelayPreloader",{{"__bbox":{{"complete":true,"result":{{"data":{{"xdt_api__v1__feed__timeline__connection":{}}}}}}}}}]]]}}</script>"#,
                    json!({ "broadcasts": [], "tray": tray }),
                    self.home_feed(viewer, 0),
                );
            }
            Some(Some(pk)) => {
                let operation = Operation::ProfilePage;
                forms.push((
                    operation.path().to_string(),
                    relay_form(
                        &load,
                        operation.friendly_name(),
                        operation.doc_id(),
                        &app_profile_variables(pk),
                        4,
                    ),
                ));
                extra_json = format!(
                    r#"<script type="application/json">{{"require":[["RouteProps",null,null,[{{"props":{{"id":"{pk}"}}}}]]]}}</script>"#
                );
            }
            Some(None) if self.named(name).is_some() => extra_json = ERROR_PAGE.to_string(),
            Some(None) => status = 404,
        }
        let boot = boot_script(viewer, &load.session, &forms);
        let html = shaped(
            Some((
                &self.account(viewer),
                self.picture(viewer, "small"),
                self.picture(viewer, "hd"),
            )),
            spin_t,
            &format!("{extra_json}<script>{boot}</script>"),
            extra_script,
        );
        Rendered {
            status,
            html,
            forms,
        }
    }
}

/// Instagram's error page, where a profile's document would be: what a name
/// nobody owns and one that blocks the viewer were served (2026-12-07).
const ERROR_PAGE: &str = r#"<script type="application/json">{"require":[["RouteDefinition",null,null,[{"canonicalRouteName":"comet.igweb.PolarisErrorRoute"}]]]}</script>"#;

/// A document shaped like the web app's: the modules the page values are
/// read from, `between` (the preloads and the app's boot), then
/// `extra_script`.
fn shaped(
    viewer: Option<(&Person, String, String)>,
    spin_t: u64,
    between: &str,
    extra_script: &str,
) -> String {
    let signed_in = viewer.is_some();
    let (polaris, lsd, relay, session) = match viewer {
        Some((p, picture, larger)) => (
            json!({
                "data": {
                    "biography": p.bio,
                    "fbid": fbid(p.pk),
                    "full_name": p.full_name,
                    "id": p.pk.to_string(),
                    "is_private": p.private,
                    "profile_pic_url": picture,
                    "profile_pic_url_hd": larger,
                    "username": p.username,
                },
                "id": p.pk.to_string(),
            }),
            lsd(p.pk),
            relay_token(p.pk),
            session_token(p.pk),
        ),
        None => (
            json!({ "data": null, "id": null }),
            "lsdLoggedOut".to_string(),
            String::new(),
            String::new(),
        ),
    };
    let site = |spin_t: u64| {
        json!({
            "client_revision": REVISION.parse::<u64>().unwrap(),
            "haste_session": HASTE,
            "hsi": HSI,
            "__spin_r": REVISION.parse::<u64>().unwrap(),
            "__spin_b": SPIN_B,
            "__spin_t": spin_t,
        })
    };
    let define = json!([
        ["SiteData", [], site(spin_t), 317],
        ["SiteData", [], site(1), 317],
        ["LSD", [], { "token": lsd }, 323],
        ["DTSGInitialData", [], { "token": relay }, 258],
        ["DTSGInitData", [], { "token": session, "async_get_token": "async" }, 3515],
        ["WebBloksVersioningID", [], { "versioningID": bloks() }, 6013],
        ["PolarisViewer", [], polaris, 1508],
    ]);
    let mut define = define;
    if signed_in {
        define.as_array_mut().unwrap().push(json!([
            "PolarisSiteData",
            [],
            { "country_code": "ES", "device_id": DEVICE_ID },
            7372
        ]));
    }
    let modules = json!({
        "require": [["ScheduledServerJS", "handle", null, [{ "__bbox": { "define": define } }]]]
    });
    let extra = if extra_script.is_empty() {
        String::new()
    } else {
        format!("<script>{extra_script}</script>")
    };
    format!(
        r#"<!doctype html><title>Instagram</title>
<script type="application/json" data-sjs>{modules}</script>
{between}{extra}"#
    )
}

/// A Relay form of the app's on `load`, its counter at `req`.
fn relay_form(load: &Load, name: &str, doc_id: &str, variables: &str, req: u32) -> String {
    let token = relay_token(load.viewer);
    let mut fields = vec![
        ("av", fbid(load.viewer)),
        ("__d", "www".into()),
        ("__user", "0".into()),
        ("__a", "1".into()),
        ("__req", base36(req)),
        ("__hs", HASTE.into()),
        ("dpr", DPR.into()),
        ("__ccg", CCG.into()),
        ("__rev", REVISION.into()),
        ("__s", load.session.clone()),
        ("__hsi", HSI.into()),
    ];
    fields.extend(BITMAPS.map(|(n, v)| (n, v.to_string())));
    fields.extend([
        ("__comet_req", "7".to_string()),
        ("jazoest", snob_ig::graphql::jazoest(&token)),
        ("lsd", lsd(load.viewer)),
        ("__spin_r", REVISION.into()),
        ("__spin_b", SPIN_B.into()),
        ("__spin_t", load.spin_t.to_string()),
        ("fb_api_caller_class", "RelayModern".into()),
        ("fb_api_req_friendly_name", name.into()),
        ("server_timestamps", "true".into()),
        ("variables", variables.into()),
        ("doc_id", doc_id.into()),
    ]);
    // `fb_dtsg` goes before `jazoest`, where the app puts it.
    let at = fields.iter().position(|(n, _)| *n == "jazoest").unwrap();
    fields.insert(at, ("fb_dtsg", token));
    encode(&fields)
}

/// The app's play report on a reels document, of `d`: the page's own
/// fields of a Relay form, without `av` and the operation, after `d`, the
/// feed's route last.
fn report_form(load: &Load, d: &str, req: u32) -> String {
    let token = relay_token(load.viewer);
    let mut fields = vec![
        ("d", d.to_string()),
        ("__d", "www".into()),
        ("__user", "0".into()),
        ("__a", "1".into()),
        ("__req", base36(req)),
        ("__hs", HASTE.into()),
        ("dpr", DPR.into()),
        ("__ccg", CCG.into()),
        ("__rev", REVISION.into()),
        ("__s", load.session.clone()),
        ("__hsi", HSI.into()),
    ];
    fields.extend(BITMAPS.map(|(n, v)| (n, v.to_string())));
    fields.extend([
        ("__comet_req", "7".to_string()),
        ("fb_dtsg", token.clone()),
        ("jazoest", snob_ig::graphql::jazoest(&token)),
        ("lsd", lsd(load.viewer)),
        ("__spin_r", REVISION.into()),
        ("__spin_b", SPIN_B.into()),
        ("__spin_t", load.spin_t.to_string()),
        ("__crn", snob_ig::graphql::CLIPS_ROUTE.into()),
    ]);
    encode(&fields)
}

/// A REST POST's form of the app's, carrying the REST token: what the app
/// sends where a person opens the activity.
fn rest_post_form(viewer: u64) -> String {
    let token = rest_token(viewer);
    encode(&[
        ("jazoest", snob_ig::graphql::jazoest(&token)),
        ("fb_dtsg", token),
    ])
}

/// The app's form to [`CLAIM_CALL`]: `fb_dtsg`, then the `jazoest` made from
/// it. The captures' token is redacted, and each `jazoest` there is the one
/// of the Relay calls of its document; the fake sends its REST token, which
/// it keeps apart from the page's so a test tells which one snob took.
fn claim_call_form(viewer: u64) -> String {
    let token = rest_token(viewer);
    encode(&[
        ("fb_dtsg", token.clone()),
        ("jazoest", snob_ig::graphql::jazoest(&token)),
    ])
}

/// The REST token of `pk`'s session, which no document shows.
pub fn rest_token(pk: u64) -> String {
    format!("rest:{pk}")
}

/// A route call's form of the app's on `load`, its counter at `req`.
fn routes_form(load: &Load, req: u32) -> String {
    let token = relay_token(load.viewer);
    let fields = vec![
        ("route_urls[0]", "/someone/".to_string()),
        ("routing_namespace", "igx_www".into()),
        ("__d", "www".into()),
        ("__user", "0".into()),
        ("__a", "1".into()),
        ("__req", base36(req)),
        ("__hs", HASTE.into()),
        ("dpr", DPR.into()),
        ("__ccg", CCG.into()),
        ("__rev", REVISION.into()),
        ("__s", load.session.clone()),
        ("__hsi", HSI.into()),
        ("__dyn", BITMAPS[0].1.into()),
        ("__csr", BITMAPS[1].1.into()),
        ("__comet_req", "7".into()),
        ("fb_dtsg", token.clone()),
        ("jazoest", snob_ig::graphql::jazoest(&token)),
        ("lsd", lsd(load.viewer)),
        ("__spin_r", REVISION.into()),
        ("__spin_b", SPIN_B.into()),
        ("__spin_t", load.spin_t.to_string()),
        ("__crn", "comet.igweb.PolarisFeedRoute".into()),
    ];
    encode(&fields)
}

/// The script that sends the app's calls as the document boots, each marked
/// as the app's and carrying the page's `navigator.maxTouchPoints`, as the
/// app's calls do. The [`CLAIM_CALL`] goes as the app sends it, with the
/// headers every recorded one carried (13 of 13 in the captures of
/// 2026-11-13, 2026-11-14 and 2026-11-21): the claim the page keeps, else
/// `0`, and the one its answer hands out kept for the next; the cookie's CSRF
/// token, the app's id and `X-ASBD-ID`, the page's revision and its web
/// session.
fn boot_script(viewer: u64, session: &str, forms: &[(String, String)]) -> String {
    const KEPT: &str = "(() => { try { return sessionStorage.getItem('www-claim-v2'); } \
        catch (e) { return null; } })()";
    const KEEP: &str = "(r) => { const fresh = r.headers.get('x-ig-set-www-claim'); \
        if (fresh) { try { sessionStorage.setItem('www-claim-v2', fresh); } catch (e) {} } }";
    const CSRF_COOKIE: &str =
        "((document.cookie.match(/(?:^|; )csrftoken=([^;]*)/) || [])[1] || '')";
    let calls: Vec<String> = forms
        .iter()
        .map(|(to, form)| {
            let name = url::form_urlencoded::parse(form.as_bytes())
                .find(|(n, _)| n == "fb_api_req_friendly_name")
                .map(|(_, v)| v.into_owned());
            let claim_call = to == CLAIM_CALL;
            let mut headers = json!({
                "Content-Type": "application/x-www-form-urlencoded",
                APP_HEADER: "1",
            });
            if claim_call {
                headers["X-Requested-With"] = json!("XMLHttpRequest");
                headers["X-ASBD-ID"] = json!(snob_ig::client_hints::ASBD_ID);
                headers["X-IG-App-ID"] = json!(snob_ig::IG_APP_ID);
                headers["X-Instagram-AJAX"] = json!(REVISION);
                headers["X-Web-Session-ID"] = json!(session);
            } else {
                headers["X-FB-LSD"] = json!(lsd(viewer));
            }
            if let Some(name) = name {
                headers["X-FB-Friendly-Name"] = json!(name);
            }
            let (claim, then) = if claim_call {
                (
                    format!(", 'X-IG-WWW-Claim': {KEPT} || '0', 'X-CSRFToken': {CSRF_COOKIE}"),
                    format!(".then({KEEP})"),
                )
            } else {
                (String::new(), String::new())
            };
            format!(
                "fetch({}, {{ method: 'POST', headers: Object.assign({headers}, \
                 {{ 'X-IG-Max-Touch-Points': String(navigator.maxTouchPoints){claim} }}), \
                 body: {} }}){then}.catch(() => {{}});",
                json!(to),
                json!(form)
            )
        })
        .collect();
    calls.join("\n")
}

fn encode(fields: &[(&str, String)]) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(fields)
        .finish()
}

fn base36(mut n: u32) -> String {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut digits = Vec::new();
    loop {
        digits.push(DIGITS[(n % 36) as usize]);
        n /= 36;
        if n == 0 {
            break;
        }
    }
    digits.reverse();
    String::from_utf8(digits).expect("ASCII digits")
}

pub fn header<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    request.headers.get(name).and_then(|v| v.to_str().ok())
}

/// Refuses the two headers a Relay call never carries, the claim and
/// `X-Requested-With`: on the web face and the REST one alike.
fn no_app_headers(request: &Request) -> Result<(), String> {
    for never in ["x-ig-www-claim", "x-requested-with"] {
        if header(request, never).is_some() {
            return Err(format!("{never} on a Relay call"));
        }
    }
    Ok(())
}

/// Whether the app sent `request`, rather than snob.
pub fn is_the_apps(request: &Request) -> bool {
    header(request, APP_HEADER).is_some()
}

/// The cookie `name` of `request`.
fn cookie(request: &Request, name: &str) -> Option<String> {
    header(request, "cookie")?
        .split(';')
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(n, _)| *n == name)
        .map(|(_, v)| v.to_string())
}

/// Whether `path` is `pattern`, where a `*` stands for one segment.
fn matches_path(pattern: &str, path: &str) -> bool {
    let (pattern, path): (Vec<&str>, Vec<&str>) =
        (pattern.split('/').collect(), path.split('/').collect());
    pattern.len() == path.len() && pattern.iter().zip(&path).all(|(p, s)| *p == "*" || p == s)
}

/// A document of the world, per the `Cookie` it is asked with.
pub struct WorldPage {
    world: World,
    script: String,
    device: bool,
}

impl WorldPage {
    /// Without the world's device cookie.
    #[must_use]
    pub fn without_a_device(mut self) -> Self {
        self.device = false;
        self
    }
}

impl Respond for WorldPage {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        self.world
            .document_answer(request, &self.script, self.device)
    }
}

/// What a session Instagram does not take is answered on the API.
fn login_required() -> ResponseTemplate {
    ResponseTemplate::new(401).set_body_raw(
        r#"{"message":"login_required","status":"fail"}"#,
        "application/json",
    )
}

/// The oracle refusing a form: a 400 that says why, never with a token.
fn wrong(reason: impl std::fmt::Display) -> ResponseTemplate {
    ResponseTemplate::new(400).set_body_string(format!("the fake refused the call: {reason}"))
}

fn json_answer(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(body.to_string(), "application/json")
}

/// The route a write from a profile is made on.
const PROFILE_ROUTE: &str = "comet.igweb.PolarisProfilePostsTabRoute";

/// The fields of a Relay form, in the app's order, `__crn` aside.
const RELAY_FIELDS: [&str; 28] = [
    "av",
    "__d",
    "__user",
    "__a",
    "__req",
    "__hs",
    "dpr",
    "__ccg",
    "__rev",
    "__s",
    "__hsi",
    "__dyn",
    "__csr",
    "__hsdp",
    "__hblp",
    "__sjsp",
    "__comet_req",
    "fb_dtsg",
    "jazoest",
    "lsd",
    "__spin_r",
    "__spin_b",
    "__spin_t",
    "fb_api_caller_class",
    "fb_api_req_friendly_name",
    "server_timestamps",
    "variables",
    "doc_id",
];

type Form = Vec<(String, String)>;

fn form_of(request: &Request) -> Form {
    url::form_urlencoded::parse(&request.body)
        .into_owned()
        .collect()
}

fn field<'a>(form: &'a Form, name: &str) -> Option<&'a str> {
    form.iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
}

/// Why the variables of a story or highlight viewer's query are not the
/// app's, written out here from the capture of 2026-11-21 (the gallery's
/// and the highlights page's the same on 2026-11-13 and 2026-11-14): the
/// reel opened, the reels opened over, a window of three after and two
/// before, and the flag; the standalone viewer's one reel and the flag. The
/// gallery closes with the legal report's flag too since the recording of
/// 2026-12-17. The reel opened may be anywhere in the reels opened over.
/// `None` for any other operation, and for a viewer's query that is the
/// app's.
fn viewer_variables_wrong(operation: Operation, variables: Option<&str>) -> Option<String> {
    let variables = variables.unwrap_or_default();
    let parsed: Value = serde_json::from_str(variables).unwrap_or(Value::Null);
    let flag =
        r#""__relay_internal__pv__PolarisCommunityNoteStoriesLabelEnabledrelayprovider":true"#;
    let reel_ids = parsed.get("reel_ids").cloned().unwrap_or(Value::Null);
    let legal = r#""__relay_internal__pv__PolarisLegalReportEnabledrelayprovider":false"#;
    let initial = parsed
        .get("initial_reel_id")
        .cloned()
        .unwrap_or(Value::Null);
    let expected = match operation {
        Operation::HighlightsPage => format!(
            r#"{{"initial_reel_id":{initial},"reel_ids":{reel_ids},"first":3,"last":2,{flag}}}"#,
        ),
        Operation::ReelGallery => format!(
            r#"{{"initial_reel_id":{initial},"reel_ids":{reel_ids},"first":3,"last":2,{flag},{legal}}}"#,
        ),
        Operation::ReelStandalone => {
            let asked = parsed.get("reel_ids_arr").cloned().unwrap_or(Value::Null);
            if asked.as_array().is_none_or(|ids| ids.len() != 1) {
                return Some("the standalone viewer opens one reel".into());
            }
            format!(r#"{{"reel_ids_arr":{asked},{flag}}}"#)
        }
        _ => return None,
    };
    (variables != expected).then(|| {
        format!(
            "{}'s variables are not the app's: {variables}",
            operation.friendly_name()
        )
    })
}

/// The cursor the home feed's page `page` ends on.
fn feed_cursor(page: usize) -> String {
    match page {
        0 => "KCEAfakecursor".into(),
        _ => format!("KCEAfakepage{page}"),
    }
}

/// Why a next page of the home feed is not the one the app asks while it
/// is scrolled, written out here from the recording of 2026-12-17 (17 of
/// 17): every key in its order, the device id of the document, twelve
/// posts, the ten flags, from the home page on its route. The cursor is
/// the call's only value. snob's carries no report of what was seen, which
/// 16 of the 17 did; the app's is refused.
/// `None` for any other operation.
fn feed_page_wrong(
    operation: Operation,
    variables: Option<&str>,
    route: Option<&str>,
    referrer: &str,
    apps: bool,
) -> Option<String> {
    if operation != Operation::HomeFeedPage {
        return None;
    }
    if apps {
        return Some("the app's own next page of the home feed".into());
    }
    let variables = variables.unwrap_or_default();
    let parsed: Value = serde_json::from_str(variables).unwrap_or(Value::Null);
    let after = parsed.get("after").cloned().unwrap_or(Value::Null);
    let flags = [
        ("PolarisShortDramaEnabled", true),
        ("PolarisProductTagIndicatorEnabled", false),
        ("PolarisLinksInMediaEnabled", true),
        ("PolarisMultiCaptionCarouselEnabled", true),
        ("PolarisFeaturesViewCountEnabled", true),
        ("PolarisThreadsStyleCommentsEnabled", false),
        ("PolarisReelsRecoDebugOverlayEnabled", false),
        ("PolarisLegalReportEnabled", false),
        ("PolarisAdDebugToolEnabled", false),
        ("PolarisSuggestedUserFeedUnitCardsEnabled", true),
    ]
    .map(|(name, on)| format!(r#""__relay_internal__pv__{name}relayprovider":{on}"#))
    .join(",");
    let expected = format!(
        r#"{{"after":{after},"before":null,"data":{{"device_id":"{DEVICE_ID}","is_async_ads_double_request":"0","is_async_ads_in_headload_enabled":"0","is_async_ads_rti":"0","rti_delivery_backend":"0"}},"first":12,"last":null,"variant":"home",{flags}}}"#
    );
    if !after.is_string() || variables != expected {
        return Some(format!(
            "the home feed's next page is not the app's: {variables}"
        ));
    }
    if route != Some("comet.igweb.PolarisFeedRoute") {
        return Some("the home feed's next page off the feed's route".into());
    }
    if url::Url::parse(referrer)
        .ok()
        .map(|url| url.path().to_string())
        != Some("/".into())
    {
        return Some("the home feed's next page asked from another page than home".into());
    }
    None
}

/// The Relay endpoints.
struct Oracle(World);

impl Respond for Oracle {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        relay_answered(&self.0, request, State::judge_relay)
    }
}

/// Why the variables of a tab's query are not the app's, written out here
/// from the captures of 2026-11-13 and 2026-11-14 (the same keys on
/// 2026-11-21) rather than taken from `snob_ig::web`, so the fake is an
/// oracle of its own: every key the app sends, in its order, with the
/// account's pk and the cursor the only values of the call's, and the five
/// reels every next page of the evening capture of 2026-11-21 asked (11 of
/// 11), which snob asks. `None` for any other operation, and for a tab's
/// query that is the app's.
fn tab_variables_wrong(operation: Operation, variables: Option<&str>) -> Option<String> {
    let variables = variables.unwrap_or_default();
    let parsed: Value = serde_json::from_str(variables).unwrap_or(Value::Null);
    let text = |key: &str| parsed.get(key).and_then(Value::as_str).unwrap_or_default();
    let cursor = |key: &str| Value::from(text(key)).to_string();
    let drama = r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true"#;
    let seo = r#""__relay_internal__pv__PolarisSEOIsCrawlerrelayprovider":false"#;
    let expected = match operation {
        Operation::ProfileReels => {
            let pk = text("user_id");
            format!(
                r#"{{"data":{{"include_feed_video":true,"page_size":12,"target_user_id":"{pk}"}},"user_id":"{pk}",{drama}}}"#
            )
        }
        Operation::ProfileReelsPage => {
            let pk = text("id");
            format!(
                r#"{{"after":{},"data":{{"include_feed_video":true,"page_size":12,"target_user_id":"{pk}"}},"first":5,"id":"{pk}",{drama}}}"#,
                cursor("after")
            )
        }
        Operation::ProfileTagged => {
            format!(
                r#"{{"count":12,"user_id":"{}",{drama},{seo}}}"#,
                text("user_id")
            )
        }
        Operation::ProfileTaggedPage => format!(
            r#"{{"after":{},"before":null,"count":12,"first":12,"last":null,"user_id":"{}",{drama},{seo}}}"#,
            cursor("after"),
            text("user_id")
        ),
        Operation::ProfileReposts => {
            format!(r#"{{"user_id":"{}",{drama},{seo}}}"#, text("user_id"))
        }
        Operation::ProfileRepostsPage => format!(
            r#"{{"max_id":{},"id":"{}",{drama},{seo}}}"#,
            cursor("max_id"),
            text("id")
        ),
        _ => return None,
    };
    let pk_named = ["user_id", "id"]
        .iter()
        .any(|key| text(key).bytes().all(|b| b.is_ascii_digit()) && !text(key).is_empty());
    (variables != expected || !pk_named).then(|| {
        format!(
            "{}'s variables are not the app's: {variables}",
            operation.friendly_name()
        )
    })
}

/// What `world` answers the Relay form of `request`, once `judge` has taken
/// it: the operation's answer, or a 400 that says why not.
fn relay_answered(
    world: &World,
    request: &Request,
    judge: fn(&mut State, &Request, &Form, u64) -> Result<Operation, String>,
) -> ResponseTemplate {
    let Some(viewer) = world.viewer_of_request(request) else {
        return login_required();
    };
    let form = form_of(request);
    let mut state = world.state();
    let operation = match judge(&mut state, request, &form, viewer) {
        Ok(operation) => operation,
        Err(reason) => return wrong(reason),
    };
    let variables: Value = field(&form, "variables")
        .and_then(|v| serde_json::from_str(v).ok())
        .unwrap_or(Value::Null);
    if operation == Operation::ProfilePage && !is_the_apps(request) {
        state
            .profile_queries
            .push(field(&form, "variables").unwrap_or_default().into());
    }
    if matches!(operation, Operation::ClipsHome | Operation::ClipsHomePage) {
        let referrer = header(request, "referer").unwrap_or_default().to_string();
        state.clips.heard(
            operation,
            &variables,
            is_the_apps(request),
            field(&form, "__crn"),
            &referrer,
        );
    }
    if operation.of_reel_comments() {
        let referrer = header(request, "referer").unwrap_or_default().to_string();
        state.clips.comments.heard(
            operation,
            &variables,
            is_the_apps(request),
            field(&form, "__crn"),
            &referrer,
        );
        if state.clips.comments.push_back {
            return ResponseTemplate::new(429).set_body_raw(
                r#"{"message":"Please wait a few minutes before you try again.","status":"fail"}"#,
                "application/json",
            );
        }
    }
    if operation
        .write()
        .is_some_and(snob_ig::graphql::Mutation::of_a_story)
    {
        let referrer = header(request, "referer").unwrap_or_default().to_string();
        state
            .stories
            .written(operation, &variables, field(&form, "__crn"), &referrer);
        return json_answer(crate::stories::answer(operation));
    }
    if operation == Operation::StorySeen {
        let referrer = header(request, "referer").unwrap_or_default().to_string();
        state.stories.seens.push(crate::stories::StorySeenSent {
            media_id: variables[snob_ig::web::SEEN_KEYS[1]]
                .as_str()
                .unwrap_or_default()
                .to_string(),
            seen_at: variables[snob_ig::web::SEEN_KEYS[4]]
                .as_i64()
                .unwrap_or_default(),
            route: field(&form, "__crn").map(str::to_string),
            referrer,
        });
        return json_answer(crate::stories::seen_answer());
    }
    if operation
        .write()
        .is_some_and(snob_ig::graphql::Mutation::of_a_post)
    {
        let referrer = header(request, "referer").unwrap_or_default().to_string();
        state.posts.written(
            operation,
            &variables,
            is_the_apps(request),
            field(&form, "__crn"),
            &referrer,
        );
        if state.posts.push_back {
            return ResponseTemplate::new(429).set_body_raw(
                r#"{"message":"Please wait a few minutes before you try again.","status":"fail"}"#,
                "application/json",
            );
        }
        let owner = variables
            .get("input")
            .and_then(|input| input.get("media_id"))
            .and_then(Value::as_str)
            .and_then(|pk| pk.parse().ok())
            .and_then(|pk| state.owner_of_post(pk))
            .unwrap_or_default();
        return json_answer(crate::posts::answer(operation, &variables, owner));
    }
    if operation
        .write()
        .is_some_and(snob_ig::graphql::Mutation::of_a_reel)
    {
        let referrer = header(request, "referer").unwrap_or_default().to_string();
        state.clips.liked_now(
            operation,
            &variables,
            is_the_apps(request),
            field(&form, "__crn"),
            &referrer,
        );
        if state.clips.push_back_on_likes {
            return ResponseTemplate::new(429).set_body_raw(
                r#"{"message":"Please wait a few minutes before you try again.","status":"fail"}"#,
                "application/json",
            );
        }
        let answer = crate::clips::like_answer(operation, &variables);
        let held = state.clips.like_waits;
        let answered = json_answer(answer);
        return match held {
            Some(wait) => answered.set_delay(wait),
            None => answered,
        };
    }
    if operation == Operation::PostLikers && state.likers_query_retired {
        return ResponseTemplate::new(200).set_body_raw(
            json!({ "errors": [{ "message": "a query this build does not serve", "severity": "CRITICAL" }], "data": null })
                .to_string(),
            "text/javascript",
        );
    }
    let answer = state.relay_answer(operation, &variables, viewer);
    let clips_wait = (operation == Operation::ClipsHome)
        .then_some(state.clips.clips_waits)
        .flatten();
    // Every read answered on either endpoint in the capture of 2026-11-13
    // came as `text/javascript` (176 of 176 on `/api/graphql`); no write was
    // in it, so a write keeps the type it had.
    match operation.write() {
        None => {
            let response =
                ResponseTemplate::new(200).set_body_raw(answer.to_string(), "text/javascript");
            match clips_wait {
                Some(wait) => response.set_delay(wait),
                None => response,
            }
        }
        Some(_) => json_answer(answer),
    }
}

/// The Relay endpoint of the REST face: the two writes, as the client sends
/// them without a browser, and nothing else.
struct RestWrites(World);

impl Respond for RestWrites {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        relay_answered(&self.0, request, State::judge_rest_write)
    }
}

/// The reels a viewer's variable `name` lists, in its order.
fn reel_ids_in(variables: &Value, name: &str) -> Vec<String> {
    variables
        .get(name)
        .and_then(Value::as_array)
        .map(|ids| {
            ids.iter()
                .filter_map(|id| match id {
                    Value::String(s) => Some(s.clone()),
                    Value::Number(n) => Some(n.to_string()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A variable that names an account, as a pk.
fn pk_in(variables: &Value, name: &str) -> Option<u64> {
    match variables.get(name)? {
        Value::String(s) => s.parse().ok(),
        Value::Number(n) => n.as_u64(),
        _ => None,
    }
}

impl State {
    /// What is wrong with a Relay form, or the operation it is.
    fn judge_relay(
        &mut self,
        request: &Request,
        form: &Form,
        viewer: u64,
    ) -> Result<Operation, String> {
        let name = field(form, "fb_api_req_friendly_name").ok_or("no friendly name")?;
        // A post's like is a reel's by name: told apart by its number.
        let operation = Operation::all_named(name)
            .find(|operation| field(form, "doc_id") == Some(operation.doc_id()))
            .or_else(|| Operation::named(name))
            .ok_or("an operation the registry does not hold")?;
        if header(request, "x-fb-friendly-name") != Some(name) {
            return Err("X-FB-Friendly-Name is not the form's".into());
        }
        if request.url.path() != operation.path() {
            return Err(format!("{name} on the wrong endpoint"));
        }
        if header(request, "x-fb-lsd") != Some(lsd(viewer).as_str())
            || field(form, "lsd") != Some(lsd(viewer).as_str())
        {
            return Err("not the document's lsd".into());
        }
        if let Some(csrf) = header(request, "x-csrftoken")
            && Some(csrf.to_string()) != cookie(request, "csrftoken")
        {
            return Err("X-CSRFToken is not the cookie's".into());
        }
        no_app_headers(request)?;
        let names: Vec<&str> = form
            .iter()
            .map(|(n, _)| n.as_str())
            .filter(|n| *n != "__crn")
            .collect();
        if names != RELAY_FIELDS {
            return Err(format!(
                "the fields are not the app's, in its order: {names:?}"
            ));
        }
        if let Some(at) = form.iter().position(|(n, _)| n == "__crn")
            && form.get(at - 1).map(|(n, _)| n.as_str()) != Some("__spin_t")
        {
            return Err("__crn out of place".into());
        }
        if field(form, "av") != Some(fbid(viewer).as_str()) {
            return Err("av is not the viewer's fbid".into());
        }
        let of_an_account = operation
            .write()
            .is_some_and(|write| !write.of_a_reel() && !write.of_a_post() && !write.of_a_story());
        if of_an_account && field(form, "__crn") != Some(PROFILE_ROUTE) {
            return Err("a write off the profile's route".into());
        }
        if let Some(why) =
            crate::clips::like_wrong(operation, field(form, "variables"), &fbid(viewer))
        {
            return Err(why);
        }
        if operation.write().is_some_and(|write| write.of_a_story()) {
            if field(form, "__crn") != Some(snob_ig::web::STORIES_ROUTE) {
                return Err("a story's like off the story viewer's route".into());
            }
            let liked = field(form, "variables")
                .and_then(|v| serde_json::from_str::<Value>(v).ok())
                .map(|v| crate::stories::story_of(&v))
                .unwrap_or_default();
            let Some(owner) = self.owner_of_story(&liked) else {
                return Err("a story's like of no story the gallery serves".into());
            };
            let address = format!("{}/stories/{owner}/{liked}/", self.base);
            if header(request, "referer") != Some(address.as_str()) {
                return Err("a story's like from another page than the story's own".into());
            }
            if let Some(why) =
                crate::stories::story_wrong(operation, field(form, "variables"), &fbid(viewer))
            {
                return Err(why);
            }
        }
        if operation == Operation::StorySeen {
            if field(form, "__crn") != Some(snob_ig::web::STORIES_ROUTE) {
                return Err("a story's seen off the story viewer's route".into());
            }
            let story = field(form, "variables")
                .and_then(|v| serde_json::from_str::<Value>(v).ok())
                .and_then(|v| {
                    v.get(snob_ig::web::SEEN_KEYS[1])?
                        .as_str()
                        .map(str::to_string)
                })
                .unwrap_or_default();
            let Some((owner, name, taken_at)) = self.story_named(&story) else {
                return Err("a story's seen of no story the gallery serves".into());
            };
            let address = format!("{}/stories/{name}/{story}/", self.base);
            if header(request, "referer") != Some(address.as_str()) {
                return Err("a story's seen from another page than the story's own".into());
            }
            let now = snob_core::clock::now_ms().get() / 1_000;
            if let Some(why) =
                crate::stories::seen_wrong(field(form, "variables"), &story, owner, taken_at, now)
            {
                return Err(why);
            }
        }
        if operation.write().is_some_and(|write| write.of_a_post()) {
            if field(form, "__crn") != Some(snob_ig::web::FEED_ROUTE) {
                return Err("a post's write off the home feed's route".into());
            }
            let home = format!("{}/", self.base);
            if header(request, "referer") != Some(home.as_str()) {
                return Err("a post's write from another page than the home page".into());
            }
            let known = |pk: u64| self.owner_of_post(pk).is_some();
            if let Some(why) =
                crate::posts::post_wrong(operation, field(form, "variables"), &fbid(viewer), known)
            {
                return Err(why);
            }
        }
        let fixed = [
            ("__d", "www"),
            ("__user", "0"),
            ("__a", "1"),
            ("__hs", HASTE),
            ("dpr", DPR),
            ("__ccg", CCG),
            ("__rev", REVISION),
            ("__hsi", HSI),
            ("__comet_req", "7"),
            ("__spin_r", REVISION),
            ("__spin_b", SPIN_B),
            ("fb_api_caller_class", "RelayModern"),
            ("server_timestamps", "true"),
        ];
        for (name, value) in fixed.into_iter().chain(BITMAPS) {
            if field(form, name) != Some(value) {
                return Err(format!("{name} is not the page's"));
            }
        }
        let token = relay_token(viewer);
        if field(form, "fb_dtsg") != Some(token.as_str())
            || field(form, "jazoest") != Some(snob_ig::graphql::jazoest(&token).as_str())
        {
            return Err("not the document's Relay token".into());
        }
        self.judge_load(request, form, viewer)?;
        // A write's is the seed, the id this fake serves it under.
        if field(form, "doc_id") != Some(operation.doc_id()) {
            return Err(format!("{name} under another doc_id"));
        }
        if let Some(why) = tab_variables_wrong(operation, field(form, "variables")) {
            return Err(why);
        }
        if let Some(why) = viewer_variables_wrong(operation, field(form, "variables")) {
            return Err(why);
        }
        if let Some(why) = feed_page_wrong(
            operation,
            field(form, "variables"),
            field(form, "__crn"),
            header(request, "referer").unwrap_or_default(),
            is_the_apps(request),
        ) {
            return Err(why);
        }
        if let Some(why) = crate::clips::variables_wrong(operation, field(form, "variables")) {
            return Err(why);
        }
        if let Some(why) = crate::clips::route_wrong(operation, field(form, "__crn")) {
            return Err(why);
        }
        if let Some(why) = crate::clips::comments_wrong(
            operation,
            field(form, "variables"),
            header(request, "referer").unwrap_or_default(),
            is_the_apps(request),
        ) {
            return Err(why);
        }
        // The likers dialog's, as the one call of the evening of 2026-11-21
        // sent them: the post's pk as text and the rings flag, from the
        // post's page.
        if operation == Operation::PostLikers {
            let variables = field(form, "variables").unwrap_or_default();
            let media = serde_json::from_str::<Value>(variables)
                .ok()
                .and_then(|v| {
                    v.get("media_id")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .filter(|pk| !pk.is_empty() && pk.bytes().all(|b| b.is_ascii_digit()));
            let Some(media) = media else {
                return Err(format!(
                    "the likers dialog's variables are not the app's: {variables}"
                ));
            };
            if variables != format!(r#"{{"media_id":"{media}","show_story_rings":true}}"#) {
                return Err(format!(
                    "the likers dialog's variables are not the app's: {variables}"
                ));
            }
            let from = header(request, "referer").unwrap_or_default();
            if !(from.contains("/p/") || from.contains("/reel/")) {
                return Err("the likers dialog asked from another page than a post's".into());
            }
        }
        match operation.family() {
            Family::RelayQuery => {
                if header(request, "x-root-field-name") != Some(operation.root_field()) {
                    return Err("X-Root-Field-Name is not the operation's".into());
                }
                if header(request, "x-bloks-version-id") != Some(bloks().as_str()) {
                    return Err("X-Bloks-Version-Id is not the page's".into());
                }
            }
            Family::Relay => {
                if header(request, "x-root-field-name").is_some() {
                    return Err("X-Root-Field-Name on /api/graphql".into());
                }
                if header(request, "x-bloks-version-id").is_some() {
                    return Err("X-Bloks-Version-Id on /api/graphql".into());
                }
            }
        }
        Ok(operation)
    }

    /// What is wrong with a write as the client sends it without a
    /// browser, or the operation it is: the twelve fields, the token the
    /// document hands a write, and a `doc_id`. Nothing but a write.
    fn judge_rest_write(
        &mut self,
        request: &Request,
        form: &Form,
        viewer: u64,
    ) -> Result<Operation, String> {
        let name = field(form, "fb_api_req_friendly_name").ok_or("no friendly name")?;
        let operation = Operation::named(name)
            .filter(|operation| operation.write().is_some())
            .ok_or("a Relay read on the REST face")?;
        if header(request, "x-fb-friendly-name") != Some(name) {
            return Err("X-FB-Friendly-Name is not the form's".into());
        }
        if request.url.path() != operation.path() {
            return Err(format!("{name} on the wrong endpoint"));
        }
        if header(request, "x-fb-lsd") != Some(lsd(viewer).as_str())
            || field(form, "lsd") != Some(lsd(viewer).as_str())
        {
            return Err("not the document's lsd".into());
        }
        if let Some(csrf) = header(request, "x-csrftoken")
            && Some(csrf.to_string()) != cookie(request, "csrftoken")
        {
            return Err("X-CSRFToken is not the cookie's".into());
        }
        no_app_headers(request)?;
        if form.len() != 12 || field(form, "av").is_some() {
            return Err("not the twelve fields of the write without a browser".into());
        }
        if field(form, "fb_dtsg") != Some(session_token(viewer).as_str()) {
            return Err("not the document's write token".into());
        }
        if field(form, "doc_id") != Some(operation.doc_id()) {
            return Err(format!("{name} under another doc_id"));
        }
        Ok(operation)
    }

    /// The per-load values of a form: a web session id handed to this
    /// viewer, its document's `__spin_t`, and a counter past every one that
    /// document has sent. The app's own calls are not held to the counter:
    /// they leave as the document boots, in no fixed order.
    fn judge_load(&mut self, request: &Request, form: &Form, viewer: u64) -> Result<(), String> {
        let session = field(form, "__s").ok_or("no __s")?;
        let load = self
            .loads
            .iter()
            .find(|l| l.session == session)
            .ok_or("a web session id no document handed out")?;
        if load.viewer != viewer {
            return Err("another account's web session id".into());
        }
        if field(form, "__spin_t") != Some(load.spin_t.to_string().as_str()) {
            return Err("not the document's __spin_t".into());
        }
        let req = field(form, "__req")
            .and_then(|r| u32::from_str_radix(r, 36).ok())
            .ok_or("a __req that does not read")?;
        let highest = self.reqs.entry(session.to_string()).or_insert(0);
        if !is_the_apps(request) && req <= *highest {
            return Err(format!("__req {req} after {highest} on the same document"));
        }
        *highest = (*highest).max(req);
        Ok(())
    }

    fn relay_answer(&mut self, operation: Operation, variables: &Value, viewer: u64) -> Value {
        match operation {
            Operation::ClipsHome | Operation::ClipsHomePage => {
                crate::clips::answer(operation, variables, |n| self.clip_item(n))
            }
            // Answered where it is kept (`relay_answered`).
            Operation::LikeReel | Operation::UnlikeReel => {
                crate::clips::like_answer(operation, variables)
            }
            Operation::LikePost
            | Operation::UnlikePost
            | Operation::SavePost
            | Operation::UnsavePost
            | Operation::Repost
            | Operation::UndoRepost => crate::posts::answer(operation, variables, 0),
            Operation::LikeStory | Operation::UnlikeStory => crate::stories::answer(operation),
            Operation::StorySeen => crate::stories::seen_answer(),
            // Refused before it is answered (`clips::route_wrong`).
            Operation::ClipsSeedMedia => json!({ "data": null }),
            Operation::ReelCommentsHeader
            | Operation::ReelComments
            | Operation::ReelCommentsPage
            | Operation::ReelReplies => {
                let owner = crate::clips::reel_of(operation, variables)
                    .map_or(FIRST_USER, |n| FIRST_USER + n as u64 % USERS);
                crate::clips::comments_answer(operation, variables, &self.base, owner)
            }
            Operation::ProfilePage => {
                let user = pk_in(variables, "id")
                    .filter(|pk| self.people.contains_key(pk) || *pk == viewer)
                    .map(|pk| self.graph_user(pk, viewer));
                json!({
                    "data": {
                        "user": user,
                        "viewer": { "user": { "pk": viewer.to_string(), "id": viewer.to_string() } },
                    },
                    "extensions": { "is_final": true },
                })
            }
            Operation::HoverCard => {
                let Some(pk) = pk_in(variables, "userID")
                    .filter(|pk| self.people.contains_key(pk) || *pk == viewer)
                else {
                    return json!({ "data": { "xig_user_by_igid_v2": { "user_dict": null } } });
                };
                json!({
                    "data": {
                        "xig_user_by_igid_v2": {
                            "user_dict": self.hover_user(pk, viewer),
                            "polaris_ordered_timeline_connection": { "edges": [] },
                            "id": fbid(pk),
                        },
                        "viewer": { "user": { "pk": viewer.to_string(), "id": viewer.to_string() } },
                    },
                    "extensions": { "is_final": true },
                })
            }
            Operation::HighlightsTray => {
                let pk = pk_in(variables, "user_id").unwrap_or_default();
                let edges: Vec<Value> = if self.may_see(viewer, pk) {
                    self.account(pk)
                        .highlights
                        .iter()
                        .map(|h| {
                            json!({ "node": {
                                "id": format!("highlight:{}", h.id),
                                "title": h.title,
                                "cover_media": { "cropped_image_version": { "url": self.media(&h.id) } },
                                "user": { "pk": pk.to_string() },
                            }})
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                json!({ "data": { "highlights": {
                    "edges": edges,
                    "page_info": { "has_next_page": false, "end_cursor": null },
                }}})
            }
            Operation::HighlightsPage | Operation::ReelGallery | Operation::ReelGalleryPage => {
                let ids = reel_ids_in(variables, "reel_ids");
                // The app's window: up to `last` reels before the one it opens
                // at and `first` from it; a page after its `after` cursor, or
                // `last` before its `before` (the capture of 2026-11-21:
                // opened at the 4th, edges 2nd to 6th; at the 2nd of five,
                // 1st to 4th; at the 1st, 1st to 3rd; then 2 or 1 a page).
                let named = |key: &str| {
                    variables
                        .get(key)
                        .and_then(Value::as_str)
                        .and_then(|id| ids.iter().position(|have| have == id))
                };
                let count = |key: &str| {
                    variables
                        .get(key)
                        .and_then(Value::as_u64)
                        .map(|n| usize::try_from(n).unwrap_or(usize::MAX))
                };
                let (from, to) = match operation {
                    Operation::ReelGalleryPage => match named("before") {
                        Some(before) => (before.saturating_sub(count("last").unwrap_or(2)), before),
                        None => {
                            let from = named("after").map_or(0, |at| at + 1);
                            (from, from.saturating_add(count("first").unwrap_or(2)))
                        }
                    },
                    _ => {
                        let at = named("initial_reel_id").unwrap_or(0);
                        (
                            at.saturating_sub(count("last").unwrap_or(2)),
                            at.saturating_add(count("first").unwrap_or(3)),
                        )
                    }
                };
                let to = to.min(ids.len());
                let window: Vec<&String> = ids.iter().take(to).skip(from).collect();
                let edges: Vec<Value> = window
                    .iter()
                    .filter_map(|id| self.reel(id, viewer, true))
                    .map(|node| json!({ "node": node, "cursor": null }))
                    .collect();
                let more = to < ids.len();
                json!({ "data": { "xdt_api__v1__feed__reels_media__connection": {
                    "edges": edges,
                    "page_info": {
                        "end_cursor": window.last(),
                        "has_next_page": more,
                        "has_previous_page": from > 0,
                        "start_cursor": window.first(),
                    },
                }}})
            }
            Operation::ReelStandalone => {
                let reels: Vec<Value> = reel_ids_in(variables, "reel_ids_arr")
                    .iter()
                    .filter_map(|id| self.reel(id, viewer, true))
                    .collect();
                json!({ "data": { "xdt_api__v1__feed__reels_media": {
                    "reels_media": reels,
                    "unviewable_authors_infos": [],
                }}})
            }
            Operation::StoriesTray => json!({ "data": null }),
            Operation::HomeFeedPage => {
                let after = variables.get("after").and_then(Value::as_str);
                match after.and_then(|after| (0..FEED_PAGES).find(|k| feed_cursor(*k) == after)) {
                    Some(page) if page + 1 < FEED_PAGES => json!({ "data": {
                        "xdt_api__v1__feed__timeline__connection": self.home_feed(viewer, page + 1),
                    }}),
                    _ => json!({ "errors": [{ "message": "a cursor no page handed out" }] }),
                }
            }
            Operation::NoteBubble => {
                json!({ "data": { "xdt_get_inbox_tray_items": { "inbox_tray_items": [] } } })
            }
            Operation::SchoolPartnerBadge => {
                let pk = pk_in(variables, "igid").unwrap_or_default();
                json!({ "data": { "xig_user_by_igid_v2": {
                    "id": pk.to_string(),
                    "school_partner": null,
                }}})
            }
            Operation::ProfilePosts | Operation::ProfilePostsPage => {
                let after = match operation {
                    Operation::ProfilePostsPage => {
                        let Some(after) = variables.get("after").and_then(Value::as_str) else {
                            return json!({ "errors": [{ "message": "a next page with no cursor" }] });
                        };
                        let Some(offset) = after
                            .strip_prefix("AQHTposts")
                            .and_then(|n| n.parse::<usize>().ok())
                        else {
                            return json!({ "errors": [{ "message": "a cursor this grid never handed out" }] });
                        };
                        offset
                    }
                    _ => 0,
                };
                let shown = variables
                    .get("username")
                    .and_then(Value::as_str)
                    .and_then(|name| self.named(name).map(|p| p.pk))
                    .filter(|pk| self.may_see(viewer, *pk));
                let posts: Vec<Value> = shown.map(|pk| self.grid_of(pk)).unwrap_or_default();
                let page: Vec<Value> = posts
                    .iter()
                    .skip(after)
                    .take(POSTS_PER_PAGE)
                    .cloned()
                    .collect();
                let next = after + page.len();
                let more = next < posts.len();
                let root = operation.root_field();
                json!({ "data": {
                    root: {
                        "edges": page.into_iter().map(|node| json!({ "node": node, "cursor": null })).collect::<Vec<_>>(),
                        "page_info": {
                            "end_cursor": more.then(|| format!("AQHTposts{next}")),
                            "has_next_page": more,
                            "has_previous_page": false,
                            "start_cursor": null,
                        },
                    },
                    "xdt_viewer": { "user": { "id": viewer.to_string() } },
                }, "extensions": { "is_final": true }})
            }
            // A tab's two queries, by pk, as the captures of 2026-11-13,
            // 2026-11-14 and 2026-11-21 shape their answers: twelve reels and
            // then as many a page as asked (snob asks five) by an opaque
            // cursor, each edge a node `XDTClipsItemDict` holding the reel and
            // no `__typename` of its own (67 of 67 on 2026-11-21); twelve
            // tagged posts a page by the pk of the last, the word `None` at
            // the end; twelve reposts a page by a `max_id`, while more are
            // available. An edge's own cursor is `null`.
            Operation::ProfileReels | Operation::ProfileReelsPage => {
                let pk = pk_in(variables, "user_id")
                    .or_else(|| pk_in(variables, "id"))
                    .unwrap_or_default();
                let posts = self.tab_of(pk, "reels", viewer);
                let (offset, size) = match operation {
                    Operation::ProfileReels => (0, REELS_FIRST_PAGE as usize),
                    _ => {
                        let after = variables.get("after").and_then(Value::as_str);
                        match after
                            .and_then(|a| a.strip_prefix("AQHTreels"))
                            .and_then(|n| n.parse::<usize>().ok())
                        {
                            Some(offset) => (
                                offset,
                                variables
                                    .get("first")
                                    .and_then(Value::as_u64)
                                    .and_then(|n| usize::try_from(n).ok())
                                    .unwrap_or(0),
                            ),
                            None => {
                                return json!({ "errors": [{ "message": "a cursor this tab never handed out" }] });
                            }
                        }
                    }
                };
                let page: Vec<Value> = posts.iter().skip(offset).take(size).cloned().collect();
                let next = offset + page.len();
                let more = next < posts.len();
                json!({ "data": {
                    "fetch__XDTUserDict": {
                        "id": pk.to_string(),
                        "clips_connection": {
                            "edges": page.into_iter().map(|media| json!({
                                "node": { "media": media, "__typename": "XDTClipsItemDict" },
                                "cursor": null,
                            })).collect::<Vec<_>>(),
                            "page_info": {
                                "end_cursor": more.then(|| format!("AQHTreels{next}")),
                                "has_next_page": more,
                            },
                        },
                    },
                }, "extensions": { "is_final": true }})
            }
            Operation::ProfileTagged | Operation::ProfileTaggedPage => {
                let pk = pk_in(variables, "user_id").unwrap_or_default();
                let posts = self.tab_of(pk, "tagged", viewer);
                let offset = match operation {
                    Operation::ProfileTagged => 0,
                    _ => {
                        let after = variables.get("after").and_then(Value::as_str);
                        match posts.iter().position(|p| p["pk"].as_str() == after) {
                            Some(at) => at + 1,
                            None => {
                                return json!({ "errors": [{ "message": "a cursor this tab never handed out" }] });
                            }
                        }
                    }
                };
                let page: Vec<Value> = posts.iter().skip(offset).take(12).cloned().collect();
                let more = offset + page.len() < posts.len();
                let end = match (more, page.last()) {
                    (true, Some(last)) => last["pk"].clone(),
                    _ => json!("None"),
                };
                json!({ "data": {
                    "xdt_api__v1__usertags__user_id__feed_connection": {
                        "edges": page.into_iter().map(|node| json!({ "node": node, "cursor": null })).collect::<Vec<_>>(),
                        "page_info": {
                            "end_cursor": end,
                            "has_next_page": more,
                            "has_previous_page": false,
                            "start_cursor": null,
                        },
                    },
                }, "extensions": { "is_final": true }})
            }
            Operation::ProfileReposts | Operation::ProfileRepostsPage => {
                let pk = pk_in(variables, "user_id")
                    .or_else(|| pk_in(variables, "id"))
                    .unwrap_or_default();
                let posts = self.tab_of(pk, "reposts", viewer);
                let offset = match operation {
                    Operation::ProfileReposts => 0,
                    _ => {
                        let after = variables.get("max_id").and_then(Value::as_str);
                        match after
                            .and_then(|a| a.strip_prefix("AQHTreposts"))
                            .and_then(|n| n.parse::<usize>().ok())
                        {
                            Some(offset) => offset,
                            None => {
                                return json!({ "errors": [{ "message": "a max_id this tab never handed out" }] });
                            }
                        }
                    }
                };
                let page: Vec<Value> = posts.iter().skip(offset).take(12).cloned().collect();
                let next = offset + page.len();
                let more = next < posts.len();
                json!({ "data": {
                    "fetch__XDTUserDict": {
                        "id": pk.to_string(),
                        "user_reposts_timeline": {
                            "repost_grid_items": page.into_iter().map(|media| json!({ "media": media })).collect::<Vec<_>>(),
                            "repost_more_available": more,
                            "repost_next_max_id": more.then(|| format!("AQHTreposts{next}")),
                        },
                    },
                }, "extensions": { "is_final": true }})
            }
            // The likers dialog, as the evening capture of 2026-11-21 shapes
            // it: the post's REST likers' sample as edges, each account with
            // the eight keys of how the viewer stands, no `is_private`, no
            // cursor and no count.
            Operation::PostLikers => {
                let media = pk_in(variables, "media_id").unwrap_or_default();
                if self.post(media, viewer).is_none() {
                    return json!({ "data": { "fetch__XDTMediaDict": null }, "extensions": { "is_final": true } });
                }
                let edges: Vec<Value> = (0..4u64)
                    .map(|n| {
                        let pk = (FIRST_USER + n).to_string();
                        json!({
                            "latest_reel_media": 0,
                            "node": {
                                "id": pk,
                                "username": format!("user{n}"),
                                "pk": pk,
                                "full_name": format!("User {n}"),
                                "profile_pic_url": self.media(&format!("face{n}")),
                                "is_verified": false,
                                "social_context": null,
                                "friendship_status": {
                                    "blocking": false,
                                    "is_feed_favorite": false,
                                    "following": n == 0,
                                    "outgoing_request": false,
                                    "followed_by": n == 1,
                                    "incoming_request": false,
                                    "is_restricted": false,
                                    "is_bestie": false,
                                },
                                "supervision_info": null,
                                "live_broadcast_visibility": null,
                                "live_broadcast_id": null,
                                "hd_profile_pic_url_info": { "url": self.media(&format!("face{n}")) },
                                "is_unpublished": false,
                            },
                        })
                    })
                    .collect();
                json!({ "data": { "fetch__XDTMediaDict": {
                    "likers_connection": { "fb_like_count": null, "edges": edges },
                    "id": media.to_string(),
                }}, "extensions": { "is_final": true }})
            }
            Operation::Follow | Operation::Unfollow => {
                let target = pk_in(variables, "target_user_id").unwrap_or_default();
                let follow = operation == Operation::Follow;
                let private = self.account(target).private;
                let me = self
                    .people
                    .entry(viewer)
                    .or_insert_with(|| Person::named(viewer, &format!("user{viewer}")));
                me.following.retain(|pk| *pk != target);
                me.requested.retain(|pk| *pk != target);
                if follow && private {
                    me.requested.push(target);
                } else if follow {
                    me.following.push(target);
                }
                let status = json!({
                    "following": self.follows(viewer, target),
                    "outgoing_request": self.requested(viewer, target),
                    "followed_by": self.follows(target, viewer),
                    "is_private": private,
                });
                let root = operation.root_field();
                json!({ "data": { root: { "friendship_status": status } }, "status": "ok" })
            }
        }
    }

    /// The `n`th reel of the feed, by one of `user0` to `user29` in turn.
    fn clip_item(&self, n: usize) -> Value {
        let owner = FIRST_USER + n as u64 % USERS;
        let person = self.account(owner);
        let mut item = crate::clips::item(n, &self.base, (owner, &person.username));
        if self.clips.liked.contains(&crate::clips::reel_pk(n)) {
            item["has_liked"] = Value::Bool(true);
        }
        if self.clips.posts.contains(&n) {
            item["product_type"] = Value::from("feed");
        }
        item
    }

    /// Account `pk` as the profile query describes it to `viewer`, with the
    /// keys of the captures of 2026-11-13 to 11-21: no flag for the default
    /// avatar, whose address says it, and no story time where the viewer may
    /// not see its stories.
    fn graph_user(&self, pk: u64, viewer: u64) -> Value {
        let person = self.account(pk);
        let own = pk == viewer;
        let relationship = (!own).then(|| {
            json!({
                "following": self.follows(viewer, pk),
                "blocking": false,
                "is_feed_favorite": false,
                "outgoing_request": self.requested(viewer, pk),
                "followed_by": self.follows(pk, viewer),
                "incoming_request": self.requested(pk, viewer),
                "is_restricted": false,
                "is_bestie": false,
                "muting": false,
                "is_muting_reel": false,
            })
        });
        let mutual: Vec<u64> = if own {
            Vec::new()
        } else {
            let followers = self.followers(pk);
            self.following(viewer)
                .into_iter()
                .filter(|f| followers.contains(f))
                .collect()
        };
        let links: Vec<Value> = mutual
            .iter()
            .take(3)
            .map(|pk| json!({ "username": self.account(*pk).username, "id": null }))
            .collect();
        let latest = self
            .may_see(viewer, pk)
            .then(|| person.stories.iter().map(|s| s.taken_at).max().unwrap_or(0));
        json!({
            "pk": pk.to_string(),
            "id": pk.to_string(),
            "fbid_v2": fbid(pk),
            "username": person.username,
            "full_name": person.full_name,
            "biography": person.bio,
            "external_url": null,
            "is_private": person.private,
            "is_verified": false,
            "is_business": false,
            "category": null,
            "follower_count": self.followers(pk).len(),
            "following_count": self.following(pk).len(),
            "media_count": person.posts + person.newer - person.deleted.len() as u64,
            "profile_pic_url": self.picture(pk, "small"),
            "hd_profile_pic_url_info": person
                .full_size_picture
                .then(|| json!({ "url": self.picture(pk, "full") })),
            "latest_reel_media": latest,
            "friendship_status": relationship,
            "mutual_followers_count": (!own).then_some(mutual.len()),
            "profile_context_links_with_user_ids": links,
        })
    }

    /// Account `pk` as the hover card describes it to `viewer`: narrower
    /// than the profile query, with the keys of its 59 answers in the
    /// captures of 2026-11-13 to 11-21 (no bio, links, category, business
    /// flag, story time, mutual count or default-avatar flag, and no muting
    /// in the relationship).
    fn hover_user(&self, pk: u64, viewer: u64) -> Value {
        let person = self.account(pk);
        let relationship = (pk != viewer).then(|| {
            json!({
                "following": self.follows(viewer, pk),
                "blocking": false,
                "is_feed_favorite": false,
                "outgoing_request": self.requested(viewer, pk),
                "followed_by": self.follows(pk, viewer),
                "incoming_request": self.requested(pk, viewer),
                "is_restricted": false,
                "is_bestie": false,
            })
        });
        json!({
            "pk": pk.to_string(),
            "full_name": person.full_name,
            "username": person.username,
            "is_verified": false,
            "profile_pic_url": self.picture(pk, "small"),
            "hd_profile_pic_url_info": person
                .full_size_picture
                .then(|| json!({ "url": self.picture(pk, "full") })),
            "is_unpublished": false,
            "follower_count": self.followers(pk).len(),
            "following_count": self.following(pk).len(),
            "media_count": person.posts + person.newer - person.deleted.len() as u64,
            "is_private": person.private,
            "friendship_status": relationship,
            "fbid_v2": fbid(pk),
            "id": pk.to_string(),
        })
    }

    /// The home feed's page `page` of [`FEED_PAGES`], the first as the home
    /// document preloads it: three posts of the accounts `viewer` follows,
    /// newest first, with an ad third, as most home documents of the
    /// captures held them (2026-11-13 to 2026-12-07: four edges, one an
    /// ad), and the cursor of the next page, none on the last.
    /// The account whose post `pk` is, when it is one of the world's.
    /// The name of the account whose story is `pk`: never a highlight's.
    /// The owner of the story of pk `pk`, by pk and by name, and when it
    /// was taken.
    fn story_named(&self, pk: &str) -> Option<(u64, String, i64)> {
        self.people.iter().find_map(|(owner, person)| {
            let story = person.stories.iter().find(|story| story.pk == pk)?;
            Some((*owner, person.username.clone(), story.taken_at))
        })
    }

    fn owner_of_story(&self, pk: &str) -> Option<String> {
        self.people
            .values()
            .find(|person| person.stories.iter().any(|story| story.pk == pk))
            .map(|person| person.username.clone())
    }

    fn owner_of_post(&self, pk: u64) -> Option<u64> {
        let owner = pk.checked_sub(FIRST_POST)? / POST_STRIDE;
        self.posts_of(owner)
            .iter()
            .any(|post| post["pk"].as_str() == Some(pk.to_string().as_str()))
            .then_some(owner)
    }

    fn home_feed(&self, viewer: u64, page: usize) -> Value {
        let mut posts: Vec<Value> = self
            .following(viewer)
            .into_iter()
            .filter(|pk| self.may_see(viewer, *pk))
            .flat_map(|pk| self.posts_of(pk))
            .collect();
        posts.sort_by_key(|post| std::cmp::Reverse(post["taken_at"].as_i64()));
        let mut edges: Vec<Value> = posts
            .into_iter()
            .skip(page * 3)
            .take(3)
            .map(|mut post| {
                post["user"]["friendship_status"] =
                    json!({ "following": true, "is_feed_favorite": false });
                post["inventory_source"] = json!("media_or_ad");
                if let Some(pk) = post["pk"].as_str().and_then(|pk| pk.parse::<u64>().ok()) {
                    post["organic_tracking_token"] = json!(crate::posts::token_of(pk));
                    post["has_liked"] = json!(self.posts.liked.contains(&pk));
                }
                json!({ "node": { "__typename": "XDTFeedItem", "media": post, "explore_story": null, "ad": null } })
            })
            .collect();
        let ad = json!({ "node": {
            "__typename": "XDTFeedItem",
            "media": null,
            "explore_story": null,
            "ad": { "ad_id": "1", "label": "Ad", "items": [] },
        }});
        edges.insert(edges.len().min(2), ad);
        let more = page + 1 < FEED_PAGES;
        json!({
            "pagination_source": null,
            "edges": edges,
            "page_info": {
                "has_next_page": more,
                "end_cursor": more.then(|| feed_cursor(page)),
                "has_previous_page": false,
                "start_cursor": null,
            },
        })
    }

    /// The posts of account `pk`, newest first, as the grid and the info
    /// read describe them: as many as its `posts` says, the first a carousel
    /// of a 3:4 photo (1080 by 1440, the tallest Instagram publishes) and a
    /// video tagging `user1`, the second a reel, the rest 4:5 photos. Each
    /// is liked by `user2` among others, and mentions `user3`.
    fn posts_of(&self, pk: u64) -> Vec<Value> {
        let person = self.account(pk);
        // The posts published since come first, the last of them first.
        (0..person.newer)
            .rev()
            .map(|k| NEWER_FROM + k)
            .chain(0..person.posts)
            .filter(|n| !person.deleted.contains(n))
            .enumerate()
            .map(|(place, n)| {
                let media = post_pk(pk, n);
                let code = code_of(media);
                let shaped = |name: &str, height: u32| {
                    json!({ "candidates": [
                        { "url": self.media(name), "width": 1080, "height": height },
                        { "url": self.media(&format!("{name}-small")), "width": 150, "height": 150 },
                    ]})
                };
                let picture = |name: &str| shaped(name, 1350);
                let mut post = json!({
                    "pk": media.to_string(),
                    "id": format!("{media}_{pk}"),
                    "code": code,
                    "taken_at": if n >= NEWER_FROM {
                        1_790_000_000 + ((n - NEWER_FROM + 1) as i64) * 86_400
                    } else {
                        1_790_000_000 - (n as i64) * 86_400
                    },
                    "media_type": 1,
                    "product_type": "feed",
                    "caption": { "text": format!("post {n} with @user3"), "pk": "1" },
                    "like_count": 10 + n,
                    "comment_count": COMMENTS,
                    "like_and_view_counts_disabled": false,
                    "top_likers": ["user2"],
                    // The faces under a post, one of them with no name, as
                    // some were in the capture of 2026-11-13.
                    "facepile_top_likers": [
                        { "pk": "1002", "username": "user2" },
                        { "id": "1003", "profile_pic_url": self.media("face") },
                    ],
                    "usertags": null,
                    "coauthor_producers": [],
                    // The third labeled as edited with AI, the rest not, as
                    // 8 grid items of 142 were in the capture of 2026-11-21;
                    // its texts the viewer's language, never read.
                    "ai_label_info": if n == 2 {
                        json!({
                            "attribution_label_text": "AI info",
                            "subtitle_text": "invented",
                            "gen_ai_detection_method": "AI_EDITED",
                            "should_read_attribution_label": true,
                        })
                    } else {
                        Value::Null
                    },
                    "user": { "pk": pk.to_string(), "username": person.username },
                    // By its place, as `Person::pinned` names it and
                    // `grid_of` serves it, so a post keeps its pin only
                    // while the newer ones that push it down say so.
                    "timeline_pinned_user_ids":
                        if person.pinned.contains(&(place as u64)) { vec![pk] } else { Vec::new() },
                    "image_versions2": picture(&media.to_string()),
                    "video_versions": null,
                    "carousel_media": null,
                });
                match n {
                    0 => {
                        post["media_type"] = json!(8);
                        post["product_type"] = json!("carousel_container");
                        post["carousel_media_count"] = json!(2);
                        post["carousel_media"] = json!([
                            {
                                "pk": (media + 1).to_string(),
                                "media_type": 1,
                                "product_type": "carousel_item",
                                "image_versions2": shaped(&format!("{media}-1"), 1440),
                                "video_versions": null,
                                "usertags": { "in": [{ "user": { "username": "user1" }, "position": [0.5, 0.5] }] },
                            },
                            {
                                "pk": (media + 2).to_string(),
                                "media_type": 2,
                                "product_type": "carousel_item",
                                "image_versions2": picture(&format!("{media}-2")),
                                "video_versions": [
                                    { "type": 101, "width": 720, "height": 1280, "url": self.video(&format!("{media}-2")) },
                                ],
                            },
                        ]);
                    }
                    1 => {
                        post["media_type"] = json!(2);
                        post["product_type"] = json!("clips");
                        post["play_count"] = json!(1234);
                        post["facepile_top_likers"] = Value::Null;
                        post["video_versions"] = json!([
                            { "type": 101, "width": 720, "height": 1280, "url": self.video(&media.to_string()) },
                            { "type": 102, "width": 720, "height": 1280, "url": self.video(&media.to_string()) },
                        ]);
                    }
                    // Hidden counts, whose like count is the placeholder 3.
                    2 => {
                        post["like_count"] = json!(3);
                        post["like_and_view_counts_disabled"] = json!(true);
                    }
                    _ => {}
                }
                self.shown(&mut post);
                post
            })
            .collect()
    }

    /// `post` with what [`World::post_shows`] says of it.
    fn shown(&self, post: &mut Value) {
        let Some(shows) = post["pk"]
            .as_str()
            .and_then(|pk| pk.parse::<u64>().ok())
            .and_then(|pk| self.post_shows.get(&pk))
        else {
            return;
        };
        if let Some(name) = &shows.location {
            post["location"] =
                json!({ "pk": "213000000", "name": name, "lat": 38.72, "lng": -9.14 });
        }
        if let Some(count) = shows.comments {
            post["comment_count"] = json!(count);
        }
        if shows.people && post["media_type"] == json!(8) {
            let account = |n: u64| {
                let pk = FIRST_USER + n;
                json!({
                    "pk": pk.to_string(),
                    "username": self.account(pk).username,
                    "profile_pic_url": self.picture(pk, "small"),
                })
            };
            post["coauthor_producers"] = json!([account(4)]);
            if let Some(Value::Array(carousel)) = post.get_mut("carousel_media") {
                for (at, item) in carousel.iter_mut().enumerate() {
                    item["usertags"] = if at == 0 {
                        json!({ "in": [
                            { "user": account(1), "position": [0.5, 0.5] },
                            { "user": account(5), "position": [0.86, 0.93] },
                            { "user": account(6) },
                        ]})
                    } else {
                        json!({ "in": [{ "user": account(7), "position": [0.3, 0.6] }] })
                    };
                }
            }
        }
        if let Some(Value::Array(carousel)) = post.get_mut("carousel_media") {
            for item in carousel {
                Self::item_shown(shows, item);
            }
        }
        Self::item_shown(shows, post);
    }

    /// One item, or a post of one item, with what `shows` says of each.
    fn item_shown(shows: &PostShows, item: &mut Value) {
        if let Some(alt) = &shows.alt {
            item["accessibility_caption"] = json!(alt);
        }
        if item["media_type"] != json!(2) {
            return;
        }
        if let Some(seconds) = shows.seconds {
            item["video_duration"] = json!(seconds);
        }
        if let Some(sound) = shows.sound {
            item["has_audio"] = json!(sound);
        }
    }

    /// Post `k` of tab `tab` of account `pk`, as the tab's answer shapes it
    /// (`whole` false) or as its info does (`whole`), following the captures
    /// of 2026-11-13, 2026-11-14 and 2026-11-21: a tab's post carries no date
    /// and no `video_versions` key, a reel no caption and no notes either. A
    /// reel is the account's, its first with hidden counts (the placeholder
    /// 3); a tagged post or a repost is another account's, its notes an
    /// object, a repost's with a note in it; and the second of either is a
    /// carousel whose items carry an `id` and no `pk`, as every one of those
    /// tabs' items did, a pk only once its info reads it. The reels tab's
    /// first post past its first page is a feed video, which counts views and
    /// no plays, as the 2026-11-21 capture's later pages served them (its
    /// first page held reels alone); every other post says `view_count: null`.
    fn tab_post(&self, pk: u64, tab: &str, k: u64, whole: bool) -> Value {
        let at = TABS.iter().position(|t| *t == tab).unwrap_or_default() as u64;
        let media = post_pk(pk, TAB_FROM + at * 100 + k);
        let author = FIRST_USER + k % USERS;
        let picture = |name: &str| {
            json!({ "candidates": [
                { "url": self.media(name), "width": 1080, "height": 1350 },
            ]})
        };
        let mut post = json!({
            "pk": media.to_string(),
            "id": format!("{media}_{pk}"),
            "code": code_of(media),
            "media_type": 1,
            "product_type": "feed",
            "caption": { "text": format!("{tab} {k}") },
            "like_count": 20 + k,
            "comment_count": 1,
            "like_and_view_counts_disabled": false,
            "user": { "pk": author.to_string(), "username": format!("user{}", k % USERS) },
            "image_versions2": picture(&media.to_string()),
            "carousel_media": null,
            "media_notes": { "items": [] },
            "view_count": null,
        });
        match tab {
            "reels" => {
                post["media_type"] = json!(2);
                if k == REELS_FIRST_PAGE {
                    // A feed video counts views, said by the tab alone.
                    if !whole {
                        post["view_count"] = json!(1000 + k);
                    }
                } else {
                    post["product_type"] = json!("clips");
                    post["play_count"] = json!(100 + k);
                }
                post["user"] =
                    json!({ "pk": pk.to_string(), "username": self.account(pk).username });
                if k == 0 {
                    post["like_count"] = json!(3);
                    post["like_and_view_counts_disabled"] = json!(true);
                }
                if whole {
                    post["video_versions"] = json!([
                        { "type": 101, "width": 720, "height": 1280, "url": self.video(&media.to_string()) },
                    ]);
                } else if let Some(fields) = post.as_object_mut() {
                    fields.remove("caption");
                    fields.remove("media_notes");
                    fields.insert("clips_tab_pinned_user_ids".into(), json!([]));
                }
            }
            "reposts" => {
                post["media_notes"] = json!({ "items": [
                    { "id": format!("{k}"), "text": format!("a note on repost {k}"), "user_id": "7" },
                ]});
            }
            _ => {}
        }
        if k == 1 && tab != "reels" {
            let owner = post["user"]["pk"].as_str().unwrap_or_default().to_string();
            post["media_type"] = json!(8);
            post["product_type"] = json!("carousel_container");
            post["carousel_media_count"] = json!(2);
            post["carousel_media"] = (1..=2)
                .map(|n| {
                    let item = media + n;
                    let mut item_of = json!({
                        "image_versions2": picture(&format!("{media}-{n}")),
                        "id": format!("{item}_{owner}"),
                        "media_overlay_info": null,
                    });
                    if whole {
                        item_of["pk"] = json!(item.to_string());
                        item_of["media_type"] = json!(1);
                        item_of["product_type"] = json!("carousel_item");
                    } else if tab == "tagged" {
                        item_of["media_type"] = json!(1);
                        item_of["carousel_media"] = Value::Null;
                        item_of["thumbnails"] = Value::Null;
                        item_of["usertags"] = Value::Null;
                    }
                    item_of
                })
                .collect();
        }
        if whole {
            post["taken_at"] = json!(1_790_000_000 - (k as i64) * 3_600);
            if post.get("video_versions").is_none() {
                post["video_versions"] = Value::Null;
            }
        }
        self.shown(&mut post);
        post
    }

    /// The posts of tab `tab` of account `pk` that `viewer` may see.
    fn tab_of(&self, pk: u64, tab: &str, viewer: u64) -> Vec<Value> {
        if !self.may_see(viewer, pk) {
            return Vec::new();
        }
        (0..self.account(pk).tab_posts)
            .map(|k| self.tab_post(pk, tab, k, false))
            .collect()
    }

    /// The posts of account `pk` in its grid's order: the ones it pinned
    /// first, then the rest from the newest. A reel's plays are its info's
    /// alone: the grid leaves them out (every post of the captures of
    /// 2026-11-13 and 2026-11-21).
    fn grid_of(&self, pk: u64) -> Vec<Value> {
        let pinned = self.account(pk).pinned;
        let mut posts = self.posts_of(pk);
        for post in &mut posts {
            if let Some(fields) = post.as_object_mut() {
                fields.remove("play_count");
            }
        }
        let at = |n: &u64| posts.get(*n as usize).cloned();
        let rest = (0..posts.len() as u64).filter(|n| !pinned.contains(n));
        pinned
            .iter()
            .filter_map(at)
            .chain(rest.filter_map(|n| at(&n)))
            .collect()
    }

    /// The post `media`, with its owner, when `viewer` may see it.
    fn post(&self, media: u64, viewer: u64) -> Option<Value> {
        let offset = media.checked_sub(FIRST_POST)?;
        let (owner, n) = (offset / POST_STRIDE, offset % POST_STRIDE);
        if !self.people.contains_key(&owner) || !self.may_see(viewer, owner) {
            return None;
        }
        // A post of one of its tabs, read by its info as a post is: whole,
        // with its date and its video's addresses.
        if let Some(tab) = n.checked_sub(TAB_FROM).map(|k| k / 100) {
            let k = (n - TAB_FROM) % 100;
            let tab = TABS.get(tab as usize)?;
            return (k < self.account(owner).tab_posts).then(|| self.tab_post(owner, tab, k, true));
        }
        let pk = media.to_string();
        self.posts_of(owner)
            .into_iter()
            .find(|post| post["pk"] == pk.as_str())
    }

    /// A video's address on the fake: an MP4, as the CDN serves one.
    fn video(&self, name: &str) -> String {
        format!("{}/media/{name}.mp4", self.base)
    }

    /// A picture's address on the fake.
    fn media(&self, name: &str) -> String {
        format!("{}/media/{name}.jpg", self.base)
    }

    /// Account `pk` as a row of a list describes it, with the keys of the
    /// 200 followers rows of the capture of 2026-11-21: every id a string,
    /// and the default avatar flagged and named by its file, with no
    /// picture id.
    fn list_row(&self, pk: u64) -> Value {
        let p = self.account(pk);
        let mut row = json!({
            "strong_id__": pk.to_string(),
            "pk": pk.to_string(),
            "pk_id": pk.to_string(),
            "id": pk.to_string(),
            "fbid_v2": fbid(pk),
            "username": p.username,
            "full_name": p.full_name,
            "profile_pic_url": self.picture(pk, "small"),
            "is_private": p.private,
            "is_verified": false,
            "account_badges": [],
            "has_anonymous_profile_picture": p.anonymous_picture,
            "latest_reel_media": p.stories.iter().map(|s| s.taken_at).max().unwrap_or(0),
            "third_party_downloads_enabled": 0,
        });
        if !p.anonymous_picture {
            row["profile_pic_id"] = json!(format!("3700000000000000000_{pk}"));
        }
        row
    }

    /// The address of account `pk`'s picture at `size` (`small`, `full`,
    /// `hd`), or the default avatar's, one unsized file for every size, when
    /// it keeps that.
    fn picture(&self, pk: u64, size: &str) -> String {
        if self.account(pk).anonymous_picture {
            format!("{}/media/{DEFAULT_AVATAR}?stp=dst-jpg_tt6", self.base)
        } else {
            self.media(&format!("{pk}-{size}"))
        }
    }

    /// A video item's manifest: its widest track and, with `sound`, its
    /// sound track, each with the keys every Representation carried on
    /// 2026-11-21 (`mimeType`, `width`, `FBContentLength`), wider than its
    /// progressive file. A video with no sound has no sound track (6 of 6).
    fn manifest_of(&self, pk: &str, sound: bool) -> String {
        let at = |track| format!("{}{}", self.base, best_track(pk, track));
        let audio = if sound {
            format!(
                concat!(
                    r#"<AdaptationSet contentType="audio">"#,
                    r#"<Representation bandwidth="64" codecs="mp4a.40.5" mimeType="audio/mp4" "#,
                    r#"FBContentLength="21"><BaseURL>{}</BaseURL></Representation></AdaptationSet>"#,
                ),
                at("audio")
            )
        } else {
            String::new()
        };
        format!(
            concat!(
                r#"<?xml version="1.0"?><MPD><Period><AdaptationSet contentType="video">"#,
                r#"<Representation bandwidth="3000" codecs="vp09.00.40.08" mimeType="video/mp4" "#,
                r#"width="1080" height="1920" FBContentLength="21"><BaseURL>{}</BaseURL>"#,
                r#"</Representation></AdaptationSet>{}</Period></MPD>"#
            ),
            at("video"),
            audio
        )
    }

    /// The reel `id` names, a pk or `highlight:<id>`, when `viewer` may see
    /// one. `graph` shapes its items as the Relay answers do.
    fn reel(&self, id: &str, viewer: u64, graph: bool) -> Option<Value> {
        let (owner, title, items) = match id.strip_prefix("highlight:") {
            Some(bare) => self.people.values().find_map(|p| {
                p.highlights
                    .iter()
                    .find(|h| h.id == bare)
                    .map(|h| (p.pk, Some(h.title.clone()), h.items.clone()))
            })?,
            None => {
                let pk: u64 = id.parse().ok()?;
                (pk, None, self.account(pk).stories)
            }
        };
        if items.is_empty() || !self.may_see(viewer, owner) {
            return None;
        }
        let owner = self.account(owner);
        let latest = items.iter().map(|item| item.taken_at).max();
        let items: Vec<Value> = items
            .iter()
            .map(|item| {
                let mut shaped = json!({
                    "pk": item.pk,
                    "id": format!("{}_{}", item.pk, owner.pk),
                    "media_type": if item.video { 2 } else { 1 },
                    "taken_at": item.taken_at,
                    "image_versions2": { "candidates": [
                        { "width": 1080, "height": 1920, "url": self.media(&item.pk) },
                    ]},
                });
                // A photo's Relay item says `null`; the REST one leaves the
                // key out, as Instagram's does.
                if item.video {
                    shaped["video_versions"] =
                        json!([{ "type": 101, "url": self.media(&format!("{}-video", item.pk)) }]);
                } else if graph {
                    shaped["video_versions"] = Value::Null;
                }
                let silent = self
                    .story_shows
                    .get(&item.pk)
                    .is_some_and(|shows| shows.silent);
                if item.video && graph && self.story_tracks {
                    shaped["video_dash_manifest"] = json!(self.manifest_of(&item.pk, !silent));
                }
                if graph || !id.starts_with("highlight:") {
                    shaped["expiring_at"] = json!(item.taken_at + 86_400);
                }
                if graph {
                    self.shows_of(item, &mut shaped);
                    shaped["has_liked"] = json!(self.stories.liked.contains(&item.pk));
                }
                shaped
            })
            .collect();
        let mut reel = json!({
            "id": id,
            "items": items,
            // The Relay reel names its owner's pk as a string (captures of
            // 2026-11-13 and 2026-11-14); the REST one is not captured yet.
            "user": {
                "pk": if graph { json!(owner.pk.to_string()) } else { json!(owner.pk) },
                "username": owner.username,
            },
        });
        // What a viewer's reel says of itself (the captures of 2026-11-21):
        // a highlight its title and its cover, an account's own reel `null`.
        if graph {
            reel["title"] = json!(title);
            reel["latest_reel_media"] = json!(latest);
            reel["cover_media"] = match id.strip_prefix("highlight:") {
                Some(bare) => json!({ "cropped_image_version": { "url": self.media(bare) } }),
                None => Value::Null,
            };
        }
        Some(reel)
    }

    /// What a viewer shows of `item` beside its picture, under the keys of
    /// the viewers' items of 2026-11-21: `null` where it has none, and a
    /// photo neither sound nor length.
    fn shows_of(&self, item: &Story, shaped: &mut Value) {
        let shows = self.story_shows.get(&item.pk).cloned().unwrap_or_default();
        if let Ok(pk) = item.pk.parse() {
            shaped["code"] = json!(snob_ig::shortcode::code_of(
                snob_ig::shortcode::MediaPk::new(pk)
            ));
        }
        shaped["original_width"] = json!(1080);
        shaped["original_height"] = json!(1920);
        shaped["has_audio"] = if item.video {
            json!(!shows.silent)
        } else {
            Value::Null
        };
        shaped["video_duration"] = if item.video {
            json!(shows.seconds.unwrap_or(STORY_SECONDS))
        } else {
            Value::Null
        };
        shaped["story_music_stickers"] = match &shows.song {
            Some((title, artist)) => json!([{ "music_asset_info": {
                "title": title,
                "display_artist": artist,
                "should_mute_audio": false,
            }}]),
            None => Value::Null,
        };
        shaped["reshared_story_media_author"] = match &shows.reshared_from {
            Some(name) => json!({
                "username": name,
                "profile_pic_url": self.media(&format!("{name}-small")),
            }),
            None => Value::Null,
        };
        shaped["wearable_attribution_info"] = match &shows.made_with {
            Some(title) => json!({
                "attribution_title": title,
                "attribution_type": "greathammerhead",
            }),
            None => Value::Null,
        };
        // A story that shares another's mentions its account too (17 of 17).
        let tagged: Vec<Value> = shows
            .reshared_from
            .iter()
            .chain(&shows.mentions)
            .map(|name| {
                json!({ "bloks_sticker": { "sticker_data": { "ig_mention": { "username": name } } } })
            })
            .collect();
        if !tagged.is_empty() {
            shaped["story_bloks_stickers"] = json!(tagged);
        }
    }
}

/// The route definitions.
struct Routes(World);

impl Respond for Routes {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let Some(viewer) = self.0.viewer_of_request(request) else {
            return login_required();
        };
        let form = form_of(request);
        let mut state = self.0.state();
        if header(request, "x-fb-lsd") != Some(lsd(viewer).as_str())
            || field(&form, "lsd") != Some(lsd(viewer).as_str())
        {
            return wrong("not the document's lsd");
        }
        if field(&form, "fb_dtsg") != Some(relay_token(viewer).as_str()) {
            return wrong("not the document's Relay token");
        }
        if header(request, "x-csrftoken").is_some() || header(request, "x-ig-www-claim").is_some() {
            return wrong("a route call carries neither the CSRF token nor the claim");
        }
        if let Err(reason) = state.judge_load(request, &form, viewer) {
            return wrong(reason);
        }
        let mut payloads = serde_json::Map::new();
        for (_, route) in form.iter().filter(|(n, _)| n.starts_with("route_urls[")) {
            let name = route.trim_matches('/');
            let blocked = state
                .named(name)
                .is_some_and(|person| state.blocking.contains(&person.pk));
            let entry = if state.route_errors.contains(&name.to_ascii_lowercase()) {
                json!({ "error": { "code": 1_357_004, "summary": "an invented error" } })
            } else if blocked {
                json!({ "error": true })
            } else if let Some(person) = state.named(name) {
                json!({ "error": false, "result": {
                    "type": "route_definition",
                    "exports": { "hostableView": { "props": { "id": person.pk.to_string() } } },
                }})
            } else {
                // A name nobody owns, as Instagram answered one on 2026-12-07.
                json!({ "error": true })
            };
            payloads.insert(route.clone(), entry);
        }
        ResponseTemplate::new(200).set_body_raw(
            format!(
                "for (;;);{}",
                json!({ "payload": { "payloads": payloads } })
            ),
            "application/x-javascript",
        )
    }
}

/// The app's router navigating: a route snob may be on, in the route
/// definitions' envelope, after the viewer's `fbid` and the route.
struct Navigations(World);

impl Respond for Navigations {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let Some(viewer) = self.0.viewer_of_request(request) else {
            return login_required();
        };
        let form = form_of(request);
        let mut state = self.0.state();
        if header(request, "x-fb-lsd") != Some(lsd(viewer).as_str())
            || field(&form, "lsd") != Some(lsd(viewer).as_str())
        {
            return wrong("not the document's lsd");
        }
        if field(&form, "fb_dtsg") != Some(relay_token(viewer).as_str()) {
            return wrong("not the document's Relay token");
        }
        if header(request, "x-csrftoken").is_some() || header(request, "x-ig-www-claim").is_some() {
            return wrong("a navigation carries neither the CSRF token nor the claim");
        }
        let names: Vec<&str> = form.iter().take(3).map(|(n, _)| n.as_str()).collect();
        if names != ["client_previous_actor_id", "route_url", "routing_namespace"] {
            return wrong(format!("not the app's navigation: {names:?}"));
        }
        if field(&form, "client_previous_actor_id") != Some(fbid(viewer).as_str()) {
            return wrong("client_previous_actor_id is not the viewer's fbid");
        }
        let route = field(&form, "route_url").unwrap_or_default().to_string();
        if !allowlist::list_route(&route) && route != allowlist::REELS {
            return wrong("a navigation to a route snob does not read from");
        }
        let referrer = header(request, "referer").unwrap_or_default();
        if !referrer.ends_with(&route) {
            return wrong("a navigation not made from its route");
        }
        if let Err(reason) = state.judge_load(request, &form, viewer) {
            return wrong(reason);
        }
        if !is_the_apps(request) {
            state.navigations.push(route);
        }
        ResponseTemplate::new(200).set_body_raw(
            format!(
                "for (;;);{}",
                json!({ "payload": { "payload": { "error": false, "result": {
                    "type": "route_definition",
                }}}})
            ),
            "application/x-javascript",
        )
    }
}

/// The play report (`snob_ig::web::UNIFIED_CVC`): judged as the web sends
/// it (`clips::report_of`), with the document's tokens and none of the
/// headers a report never carried, kept, and echoed.
struct Reports(World);

impl Respond for Reports {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let Some(viewer) = self.0.viewer_of_request(request) else {
            return login_required();
        };
        let form = form_of(request);
        let mut state = self.0.state();
        if header(request, "x-fb-lsd") != Some(lsd(viewer).as_str())
            || field(&form, "lsd") != Some(lsd(viewer).as_str())
        {
            return wrong("not the document's lsd");
        }
        if field(&form, "fb_dtsg") != Some(relay_token(viewer).as_str()) {
            return wrong("not the document's Relay token");
        }
        for never in ["x-csrftoken", "x-ig-app-id", "x-fb-friendly-name"] {
            if header(request, never).is_some() {
                return wrong(format!("a play report carries no {never}"));
            }
        }
        let apps = is_the_apps(request);
        let referrer = header(request, "referer").unwrap_or_default();
        let of_a_story = field(&form, "__crn") == Some(snob_ig::web::STORIES_ROUTE);
        let report = if of_a_story {
            crate::clips::story_report_of(&form, referrer, |pk| state.owner_of_story(pk))
        } else {
            crate::clips::report_of(&form, referrer, apps)
        };
        let report = match report {
            Ok(report) => report,
            Err(why) => return wrong(why),
        };
        if let Err(reason) = state.judge_load(request, &form, viewer) {
            return wrong(reason);
        }
        let answer = crate::clips::report_answer(&report);
        if of_a_story {
            state.stories.reports.push(report);
            return ResponseTemplate::new(200).set_body_raw(answer, "application/x-javascript");
        }
        state.clips.reports.push(report);
        if state.clips.push_back_on_reports {
            return ResponseTemplate::new(429).set_body_raw(
                r#"{"message":"Please wait a few minutes before you try again.","status":"fail"}"#,
                "application/json",
            );
        }
        ResponseTemplate::new(200).set_body_raw(answer, "application/x-javascript")
    }
}

/// `friendships/show_many`, which answers how the viewer stands with each
/// account asked about.
struct Statuses(World);

impl Respond for Statuses {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let Some(viewer) = self.0.viewer_of_request(request) else {
            return login_required();
        };
        let form = form_of(request);
        let mut state = self.0.state();
        let token = rest_token(viewer);
        if field(&form, "fb_dtsg") != Some(token.as_str())
            || field(&form, "jazoest") != Some(snob_ig::graphql::jazoest(&token).as_str())
        {
            return wrong("not the session's REST token");
        }
        if header(request, "x-instagram-ajax") != Some(REVISION) {
            return wrong("X-Instagram-AJAX is not the page's revision");
        }
        if let Some(csrf) = header(request, "x-csrftoken")
            && Some(csrf.to_string()) != cookie(request, "csrftoken")
        {
            return wrong("X-CSRFToken is not the cookie's");
        }
        let ids = field(&form, "user_ids").unwrap_or_default().to_string();
        let mut statuses = serde_json::Map::new();
        for pk in ids.split(',').filter_map(|pk| pk.parse::<u64>().ok()) {
            statuses.insert(
                pk.to_string(),
                json!({
                    "following": state.follows(viewer, pk),
                    "is_bestie": false,
                    "is_feed_favorite": false,
                    "is_private": state.account(pk).private,
                    "is_restricted": false,
                    "text_post_app_pre_following": false,
                    "incoming_request": state.requested(pk, viewer),
                    "outgoing_request": state.requested(viewer, pk),
                }),
            );
        }
        if !is_the_apps(request) {
            state.statuses.push(ids);
        }
        json_answer(json!({
            "friendship_statuses": statuses,
            "status": "ok",
            "status_code": "200",
        }))
    }
}

/// The friendship lists.
struct Lists(World);

impl Respond for Lists {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let after = self.0.state().slow_lists;
        let answer = self.answer(request);
        match after {
            Some(after) => answer.set_delay(after),
            None => answer,
        }
    }
}

impl Lists {
    fn answer(&self, request: &Request) -> ResponseTemplate {
        let Some(viewer) = self.0.viewer_of_request(request) else {
            return login_required();
        };
        let segments: Vec<&str> = request.url.path().split('/').collect();
        let (Some(pk), Some(kind)) = (
            segments.get(4).and_then(|s| s.parse::<u64>().ok()),
            segments.get(5),
        ) else {
            return wrong("not a list");
        };
        let query: HashMap<String, String> = request.url.query_pairs().into_owned().collect();
        let mut state = self.0.state();
        if !state.may_see(viewer, pk) {
            return ResponseTemplate::new(400).set_body_raw(
                r#"{"message":"Not authorized to view user","status":"fail"}"#,
                "application/json",
            );
        }
        let (rows, size) = match *kind {
            "followers" => {
                state
                    .search_surfaces
                    .push(query.get("search_surface").cloned());
                (state.followers(pk), query.get("count"))
            }
            "following" => (state.following(pk), query.get("count")),
            _ => {
                let followers = state.followers(pk);
                let mutual = state
                    .following(viewer)
                    .into_iter()
                    .filter(|f| followers.contains(f))
                    .collect();
                (mutual, query.get("page_size"))
            }
        };
        let size: usize = size.and_then(|s| s.parse().ok()).unwrap_or(12).max(1);
        let capped = state.capped.contains(&(pk, *kind));
        let size = if capped { CAPPED_ROWS } else { size };
        let offset = match query.get("max_id") {
            None => 0,
            Some(cursor) => match offset_of(kind, cursor) {
                Some(offset) => offset,
                None => return wrong("a max_id this list never handed out"),
            },
        };
        let first = !query.contains_key("max_id");
        if !first {
            state
                .later_claims
                .push(header(request, "x-ig-www-claim").unwrap_or_default().into());
        }
        let mut page = Vec::new();
        let mut next = offset;
        for slot in 0..size {
            let repeat = state
                .repeat_every
                .is_some_and(|n| offset > 0 && n > 0 && (slot + 1) % n == 0);
            if repeat {
                page.push(rows[0]);
            } else if let Some(pk) = rows.get(next) {
                page.push(*pk);
                next += 1;
            } else {
                break;
            }
        }
        let users: Vec<Value> = page
            .iter()
            .map(|row| {
                let mut row = state.list_row(*row);
                // On 139 following rows of 140 of the capture of 2026-11-21.
                if *kind == "following" {
                    row["is_favorite"] = json!(false);
                }
                row
            })
            .collect();
        let more = next < rows.len() && !capped;
        let mut body = json!({ "users": users, "big_list": more, "status": "ok" });
        if more {
            body["next_max_id"] = json!(match *kind {
                "following" => following_cursor(next),
                _ => list_cursor(next),
            });
        }
        if *kind != "mutual_followers" {
            body["has_more"] = json!(more);
            body["page_size"] = json!(page.len());
            body["follow_ranking_token"] = json!(format!(
                "00000000-0000-4000-8000-{viewer:012}|1790000000|abc"
            ));
            body["should_limit_list_of_followers"] = json!(capped && *kind == "followers");
            body["should_limit_list_of_followings"] = json!(capped && *kind == "following");
            body["use_clickable_see_more"] = json!(false);
            body["show_spam_follow_request_tab"] = json!(false);
        }
        // On every following page of the capture of 2026-11-21.
        if *kind == "following" {
            body["hidden_following_account_count"] = json!(0);
        }
        if *kind == "followers" && pk == viewer && first {
            let not_followed: Vec<Value> = rows
                .iter()
                .filter(|f| !state.follows(viewer, **f))
                .take(2)
                .map(|f| state.list_row(*f))
                .collect();
            body["groups"] = json!([{
                "group": "non_recip_followers",
                "title": "People you do not follow back",
                "context": "",
                "facepile": not_followed,
                "subtitle": "",
                "subtitle_button_text": "",
                "category": "",
                "actions": ["remove_follower"],
                "show_hashtag_icon": false,
            }]);
            body["more_groups_available"] = json!(false);
        }
        json_answer(body)
    }
}

/// The app's [`CLAIM_CALL`], answered with the Facebook account linked to
/// the viewer, its keys as in the capture of 2026-11-21, and [`CLAIM`] while
/// the call carries none yet ([`hands_out_the_claim`]).
struct Claims(World);

impl Respond for Claims {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let Some(viewer) = self.0.viewer_of_request(request) else {
            return login_required();
        };
        let form = form_of(request);
        let token = rest_token(viewer);
        let names: Vec<&str> = form.iter().map(|(name, _)| name.as_str()).collect();
        if names != ["fb_dtsg", "jazoest"]
            || field(&form, "fb_dtsg") != Some(token.as_str())
            || field(&form, "jazoest") != Some(snob_ig::graphql::jazoest(&token).as_str())
        {
            return wrong("not the app's form to the claim call");
        }
        if header(request, "x-instagram-ajax") != Some(REVISION)
            || header(request, "x-ig-app-id") != Some(snob_ig::IG_APP_ID)
            || header(request, "x-csrftoken").map(str::to_string) != cookie(request, "csrftoken")
        {
            return wrong("not the app's headers on the claim call");
        }
        let state = self.0.state();
        let person = state.account(viewer);
        let mut answer = json_answer(json!({
            "fbAccount": {
                "obfuscated_account_id": format!("fb-of-{viewer}"),
                "profile_pic_url": state.media(&format!("{viewer}-small")),
                "display_name": person.full_name,
                "sso_login_available": false,
                "is_sso_enabled": true,
            },
            "status": "ok",
        }));
        if hands_out_the_claim(header(request, "x-ig-www-claim")) {
            answer = answer.insert_header("x-ig-set-www-claim", CLAIM);
        }
        answer
    }
}

/// How many posts a page of the grid holds: the app's twelve.
const POSTS_PER_PAGE: usize = 12;

/// The pk of every post is `FIRST_POST + owner * POST_STRIDE + n`, so the
/// owner and the post are read back from it.
const FIRST_POST: u64 = 3_800_000_000_000_000_000;
const POST_STRIDE: u64 = 1_000;

/// How many comments a post has unless a test says
/// ([`PostShows::comments`]): two pages of them.
pub const COMMENTS: u64 = 20;

/// How many comments a page of them holds.
pub const COMMENTS_PER_PAGE: u64 = 15;

/// How many replies comment `n` of a post has, as its page counts them: the
/// first three, the third nine, none shown under either, as no comment of
/// the capture of 2026-11-21 showed one (0 of 60). The first's thread hands
/// out all three and says no more, as the whole threads of the captures of
/// 2026-11-13 and 2026-11-21 did; the third's two fewer, and says so with a
/// cursor, as the one short thread of 2026-11-21 did (7 of 12, with
/// `has_more_head_child_comments` and `next_min_child_cursor`).
pub fn replies_of(n: u64) -> u64 {
    match n {
        0 => 3,
        2 => 9,
        _ => 0,
    }
}

/// The pk of account `owner`'s post `n`.
pub fn post_pk(owner: u64, n: u64) -> u64 {
    FIRST_POST + owner * POST_STRIDE + n
}

/// The pk of post `k` of tab `tab` (`reels`, `tagged` or `reposts`) of
/// account `owner`, which [`Person::tab_posts`] says how many of it holds;
/// `None` for another tab.
pub fn tab_post_pk(owner: u64, tab: &str, k: u64) -> Option<u64> {
    let at = TABS.iter().position(|t| *t == tab)? as u64;
    Some(post_pk(owner, TAB_FROM + at * 100 + k))
}

/// Where the posts an account published later are numbered from
/// (`Person::newer`), past any number its first posts take.
const NEWER_FROM: u64 = 500;

/// The pk of the `k`-th post account `owner` published since its first
/// ones, counted from 0.
pub fn newer_post(owner: u64, k: u64) -> u64 {
    post_pk(owner, NEWER_FROM + k)
}

/// The code a post's address carries: its pk in base64url, eleven
/// characters, as Instagram writes it.
pub fn code_of(pk: u64) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    (0..11)
        .rev()
        .map(|i| ALPHABET[((u128::from(pk) >> (6 * i)) & 63) as usize] as char)
        .collect()
}

/// A post and its comments, as the app reads them when a post opens: by
/// pk, with the REST family's headers, the comments a page of fifteen at a
/// time by the `min_id` the page before handed out.
struct Posts(World);

impl Respond for Posts {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        self.0
            .state()
            .post_reads
            .push(request.url.path().to_string());
        let Some(viewer) = self.0.viewer_of_request(request) else {
            return login_required();
        };
        if header(request, "x-requested-with") != Some("XMLHttpRequest")
            || header(request, "x-ig-app-id").is_none()
        {
            return wrong("not the app's REST headers");
        }
        let segments: Vec<&str> = request.url.path().split('/').collect();
        let (Some(media), Some(kind)) = (
            segments.get(4).and_then(|s| s.parse::<u64>().ok()),
            segments.get(5),
        ) else {
            return wrong("not a post");
        };
        let query: Vec<(String, String)> = request.url.query_pairs().into_owned().collect();
        let state = self.0.state();
        let not_shown = || {
            ResponseTemplate::new(400).set_body_raw(
                r#"{"message":"Media not found or unavailable","status":"fail"}"#,
                "application/json",
            )
        };
        let Some(post) = state.post(media, viewer) else {
            return not_shown();
        };
        let shows = state.post_shows.get(&media);
        let total = shows.and_then(|shows| shows.comments).unwrap_or(COMMENTS);
        // A thread's replies, as the captures shape them: asked with the
        // app's three keys and an empty cursor, as many replies as the
        // comment counts or fewer (`replies_of`), nothing more to read, and
        // the comment it is under named with its post. A comment the post
        // does not hold is a refusal.
        if let Some(&"child_comments") = segments.get(7) {
            let keys: Vec<(&str, &str)> = query
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            if keys
                != [
                    ("min_id", ""),
                    ("is_chronological", "true"),
                    ("paging_direction", "view_more"),
                ]
            {
                return wrong(format!("not the app's replies query: {keys:?}"));
            }
            let comment = segments.get(6).copied().unwrap_or_default();
            let Some(n) = comment
                .strip_prefix("1800000000000")
                .and_then(|n| n.parse::<u64>().ok())
                .filter(|n| *n < total && replies_of(*n) > 0)
            else {
                return ResponseTemplate::new(400).set_body_raw(
                    r#"{"message":"Comment not found","status":"fail"}"#,
                    "application/json",
                );
            };
            let handed = if n == 0 {
                replies_of(n)
            } else {
                replies_of(n) - 2
            };
            let short = handed < replies_of(n);
            let replies: Vec<Value> = (0..handed)
                .map(|r| {
                    json!({
                        "pk": format!("1810000000000{n:02}{r:02}"),
                        "text": format!("reply {r} to comment {n}"),
                        "created_at": 1_790_000_200 + r as i64,
                        // As text and as a number in one answer, as captured,
                        // with the author's small picture.
                        "user": if r % 2 == 0 {
                            json!({
                                "pk": FIRST_USER + r % USERS,
                                "username": format!("user{}", r % USERS),
                                "profile_pic_url": state.picture(FIRST_USER + r % USERS, "small"),
                            })
                        } else {
                            json!({
                                "pk": (FIRST_USER + r % USERS).to_string(),
                                "username": format!("user{}", r % USERS),
                                "profile_pic_url": state.picture(FIRST_USER + r % USERS, "small"),
                            })
                        },
                        "comment_like_count": 0,
                        "child_comment_index": r,
                        "is_edited": false,
                        "parent_comment_id": comment,
                    })
                })
                .collect();
            let mut body = json!({
                "child_comment_count": replies_of(n),
                "child_comments": replies,
                "has_more_head_child_comments": short,
                "has_more_tail_child_comments": false,
                "is_ranked_replies": false,
                "parent_comment": { "pk": comment, "media_id": media.to_string() },
                "status": "ok",
            });
            if short {
                body["next_min_child_cursor"] = json!(format!("AQHT{}", "x".repeat(86)));
                // 3 where the one short thread of 2026-11-21 counted 12 and
                // handed 7: how it relates to those is not known, and snob
                // does not read it.
                body["num_head_child_comments"] = json!(3);
            }
            return json_answer(body);
        }
        if *kind == "info" {
            if !query.is_empty() {
                return wrong("the info read takes no query");
            }
            return json_answer(json!({ "items": [post], "num_results": 1, "status": "ok" }));
        }
        // A sample of four, the viewer following the first, and the count
        // the post has, or a real one behind hidden counts: as the answer of
        // the capture of 2026-11-13 is shaped, with no cursor.
        if *kind == "likers" {
            if !query.is_empty() {
                return wrong("the likers read takes no query");
            }
            let count = if post["like_and_view_counts_disabled"] == json!(true) {
                json!(40)
            } else {
                post["like_count"].clone()
            };
            let users: Vec<Value> = (0..4u64)
                .map(|n| {
                    json!({
                        "pk": (FIRST_USER + n).to_string(),
                        "username": format!("user{n}"),
                        "full_name": format!("User {n}"),
                        "is_private": false,
                        "is_verified": false,
                        "profile_pic_url": state.media(&format!("face{n}")),
                        "friendship_status": { "following": n == 0, "followed_by": n == 1 },
                    })
                })
                .collect();
            return json_answer(json!({
                "users": users,
                "user_count": count,
                "follow_ranking_token": "invented",
                "status": "ok",
            }));
        }
        if shows.is_some_and(|shows| shows.comments_refused) {
            return not_shown();
        }
        let keys: Vec<&str> = query.iter().map(|(k, _)| k.as_str()).collect();
        let offset = match keys.as_slice() {
            ["can_support_threading", "permalink_enabled"] => 0,
            ["can_support_threading", "min_id", "sort_order"] => {
                let cursor: Value = serde_json::from_str(&query[1].1).unwrap_or(Value::Null);
                match cursor
                    .get("cached_comments_cursor")
                    .and_then(Value::as_str)
                    .and_then(|n| n.parse::<u64>().ok())
                {
                    Some(offset) => offset,
                    None => return wrong("a cursor this post never handed out"),
                }
            }
            _ => return wrong(format!("not the app's comments query: {keys:?}")),
        };
        let end = (offset + COMMENTS_PER_PAGE).min(total);
        let comments: Vec<Value> = (offset..end)
            .map(|n| {
                json!({
                    "pk": format!("1800000000000{n:04}"),
                    "text": format!("comment {n}"),
                    "created_at": 1_790_000_100 + n as i64,
                    "user": {
                        "pk": (FIRST_USER + n % USERS).to_string(),
                        "username": format!("user{}", n % USERS),
                        "profile_pic_url": state.picture(FIRST_USER + n % USERS, "small"),
                    },
                    "comment_like_count": n,
                    "child_comment_count": replies_of(n),
                    "preview_child_comments": [],
                    // The second comment was edited, the rest not (`is_edited`
                    // on 60 comments of 60 in the capture of 2026-11-21).
                    "is_edited": n == 1,
                })
            })
            .collect();
        let mut body = json!({
            "comments": comments,
            "comment_count": total,
            "has_more_comments": false,
            "has_more_headload_comments": end < total,
            "status": "ok",
        });
        if end < total {
            body["next_min_id"] = json!(
                json!({ "cached_comments_cursor": end.to_string(), "bifilter_token": "invented" })
                    .to_string()
            );
        }
        json_answer(body)
    }
}

/// The REST reads the client sends without a browser.
struct Legacy(World);

impl Respond for Legacy {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let Some(viewer) = self.0.viewer_of_request(request) else {
            return login_required();
        };
        let path = request.url.path();
        let query: HashMap<String, String> = request.url.query_pairs().into_owned().collect();
        let state = self.0.state();
        let segments: Vec<&str> = path.split('/').collect();
        if path == "/api/v1/users/web_profile_info/" {
            let Some(person) = query.get("username").and_then(|n| state.named(n)) else {
                return ResponseTemplate::new(404)
                    .set_body_raw(r#"{"message":"","status":"fail"}"#, "application/json");
            };
            return json_answer(
                json!({ "data": { "user": state.web_profile_info(person.pk, viewer) }, "status": "ok" }),
            );
        }
        if path.starts_with("/api/v1/users/") {
            let pk: u64 = segments[4].parse().unwrap_or_default();
            let person = state.account(pk);
            return json_answer(json!({ "user": {
                "pk": pk,
                "username": person.username,
                "full_name": person.full_name,
                "biography": person.bio,
                "profile_pic_url": state.picture(pk, "small"),
                "hd_profile_pic_url_info": { "url": state.picture(pk, "full"), "width": 1080, "height": 1080 },
            }, "status": "ok" }));
        }
        if path.starts_with("/api/v1/highlights/") {
            let pk: u64 = segments[4].parse().unwrap_or_default();
            let tray: Vec<Value> = if state.may_see(viewer, pk) {
                state
                    .account(pk)
                    .highlights
                    .iter()
                    .map(|h| {
                        json!({
                            "id": format!("highlight:{}", h.id),
                            "title": h.title,
                            "media_count": h.items.len(),
                            "created_at": h.items.first().map(|i| i.taken_at),
                            "updated_timestamp": h.items.last().map(|i| i.taken_at),
                            "cover_media": { "cropped_image_version": { "url": state.media(&h.id) } },
                        })
                    })
                    .collect()
            } else {
                Vec::new()
            };
            return json_answer(json!({ "tray": tray, "status": "ok" }));
        }
        let reels: Vec<Value> = query
            .get("reel_ids")
            .map(|ids| {
                ids.split(',')
                    .filter_map(|id| state.reel(id, viewer, false))
                    .collect()
            })
            .unwrap_or_default();
        json_answer(json!({ "reels_media": reels, "status": "ok" }))
    }
}

impl State {
    /// Account `pk` as `web_profile_info` describes it to `viewer`.
    fn web_profile_info(&self, pk: u64, viewer: u64) -> Value {
        let person = self.account(pk);
        let own = pk == viewer;
        let followers = self.followers(pk);
        let mutual: Vec<u64> = self
            .following(viewer)
            .into_iter()
            .filter(|f| !own && followers.contains(f))
            .collect();
        json!({
            "id": pk.to_string(),
            "username": person.username,
            "full_name": person.full_name,
            "is_private": person.private,
            "is_verified": false,
            "followed_by_viewer": self.follows(viewer, pk),
            "requested_by_viewer": self.requested(viewer, pk),
            "follows_viewer": self.follows(pk, viewer),
            "has_requested_viewer": self.requested(pk, viewer),
            "profile_pic_url": self.picture(pk, "small"),
            "profile_pic_url_hd": self.picture(pk, "hd"),
            "edge_followed_by": { "count": followers.len() },
            "edge_follow": { "count": self.following(pk).len() },
            "edge_owner_to_timeline_media": {
                "count": person.posts + person.newer - person.deleted.len() as u64
            },
            "edge_mutual_followed_by": {
                "count": mutual.len(),
                "edges": mutual.iter().take(3).map(|pk| json!({ "node": { "username": self.account(*pk).username } })).collect::<Vec<_>>(),
            },
            "highlight_reel_count": person.highlights.len(),
            "biography": person.bio,
        })
    }
}
