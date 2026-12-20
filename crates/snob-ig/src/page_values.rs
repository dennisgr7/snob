use serde_json::Value;
use snob_core::Pk;
use snob_core::secret::Secret;

pub const DEFINED: [&str; 7] = [
    "PolarisViewer",
    "SiteData",
    "LSD",
    "DTSGInitialData",
    "DTSGInitData",
    "WebBloksVersioningID",
    "PolarisSiteData",
];

pub fn marker(name: &str) -> String {
    format!("[\"{name}\",[],")
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Viewer {
    pub pk: Pk,
    pub username: String,
    pub fbid: String,
    #[serde(default)]
    pub face: Face,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Face {
    pub full_name: Option<String>,
    pub biography: Option<String>,
    pub picture: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    pub revision: String,
    pub hsi: String,
    pub haste_session: String,
    pub spin_r: String,
    pub spin_b: String,
    pub spin_t: String,
}

#[derive(Debug, Clone, Default)]
pub struct PageValues {
    pub viewer: Option<Viewer>,
    pub site: Option<Site>,
    pub lsd: Option<Secret>,
    pub relay_dtsg: Option<Secret>,
    pub session_dtsg: Option<Secret>,
    pub bloks_version: Option<String>,
    pub device_id: Option<Secret>,
    pub web_session: Option<String>,
    pub touch_points: Option<String>,
    pub signed_out: bool,
}

impl PageValues {
    pub fn parse(document: &str) -> Self {
        Self::read(|name| defined(document, name))
    }

    pub fn from_definitions<'a>(definition: impl Fn(&str) -> Option<&'a str>) -> Self {
        Self::read(|name| defined(definition(name)?, name))
    }

    fn read(defined: impl Fn(&str) -> Option<Value>) -> Self {
        let token = |name| {
            defined(name)
                .and_then(|v| string(v.get("token")))
                .map(Secret::new)
        };
        let polaris_viewer = defined("PolarisViewer");
        Self {
            signed_out: polaris_viewer
                .as_ref()
                .is_some_and(|v| v.get("id").is_some_and(Value::is_null)),
            viewer: polaris_viewer.and_then(|v| viewer(&v)),
            site: defined("SiteData").and_then(|v| site(&v)),
            lsd: token("LSD"),
            relay_dtsg: token("DTSGInitialData"),
            session_dtsg: token("DTSGInitData"),
            bloks_version: defined("WebBloksVersioningID")
                .and_then(|v| string(v.get("versioningID"))),
            device_id: defined("PolarisSiteData")
                .and_then(|v| string(v.get("device_id")))
                .filter(|id| device_id(id).is_some())
                .map(Secret::new),
            web_session: None,
            touch_points: None,
        }
    }
}

pub fn touch_points(value: &str) -> Option<&str> {
    ((1..=3).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit())).then_some(value)
}

pub fn device_id(value: &str) -> Option<&str> {
    ((1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-'))
    .then_some(value)
}

pub fn web_session_id(value: &str) -> Option<&str> {
    let mut segments = 0;
    for segment in value.split(':') {
        if segment.is_empty() || !segment.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        segments += 1;
    }
    (segments == 3).then_some(value)
}

fn defined(text: &str, name: &str) -> Option<Value> {
    let marker = marker(name);
    let at = text.find(&marker)? + marker.len();
    serde_json::Deserializer::from_str(&text[at..])
        .into_iter::<Value>()
        .next()?
        .ok()
        .filter(Value::is_object)
}

fn viewer(value: &Value) -> Option<Viewer> {
    let data = value.get("data")?;
    Some(Viewer {
        pk: string(value.get("id"))?.parse().ok()?,
        username: string(data.get("username"))?,
        fbid: string(data.get("fbid"))?,
        face: Face {
            full_name: string(data.get("full_name")),
            biography: string(data.get("biography")),
            picture: string(data.get("profile_pic_url")),
        },
    })
}

fn site(value: &Value) -> Option<Site> {
    Some(Site {
        revision: string(value.get("client_revision"))?,
        hsi: string(value.get("hsi"))?,
        haste_session: string(value.get("haste_session"))?,
        spin_r: string(value.get("__spin_r"))?,
        spin_b: string(value.get("__spin_b"))?,
        spin_t: string(value.get("__spin_t"))?,
    })
}

fn string(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOGGED_IN: &str = r#"<!DOCTYPE html><html><head>
<script type="application/json" data-sjs>{"require":[["ScheduledServerJS","handle",null,[{"__bbox":{"define":[["LSDatabaseSingletonLazyWrapper",[],{"token":"WRONG"},1],["SiteData",[],{"server_revision":1000000001,"client_revision":1000000001,"tier":"","haste_session":"20000.HYP:instagram_web_pkg.2.1...0","hsi":"7000000000000000001","__spin_r":1000000001,"__spin_b":"trunk","__spin_t":1790000001},317],["LSD",[],{"token":"lsdTokenAAAAAAAAAAAAAA"},323],["DTSGInitialData",[],{"token":"relay:token:one"},258],["DTSGInitData",[],{"token":"session:token:one","async_get_token":"async:token:one"},3515],["WebBloksVersioningID",[],{"versioningID":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"},6013],["PolarisSiteData",[],{"country_code":"ES","device_id":"0A1B2C3D-0000-4000-8000-00000000000F"},7372]]}}]]]}</script>
</head><body>
<script type="application/json" data-sjs>{"require":[["ScheduledServerJS","handle",null,[{"__bbox":{"define":[["PolarisViewer",[],{"data":{"id":"1234567890","username":"some.viewer","full_name":"Some Viewer","fbid":"17841400000000001","is_private":true,"profile_pic_url":"https://example.invalid/a.jpg"},"id":"1234567890"},1508],["SiteData",[],{"client_revision":1000000001,"haste_session":"20000.HYP:instagram_web_pkg.2.1...0","hsi":"7000000000000000001","__spin_r":1000000001,"__spin_b":"trunk","__spin_t":1790000002},317],["DTSGInitialData",[],{"token":"relay:token:two"},258],["DTSGInitData",[],{"token":"session:token:two","async_get_token":"async:token:two"},3515]]}}]]]}</script>
</body></html>"#;

    #[test]
    fn a_logged_in_document_carries_every_value() {
        let values = PageValues::parse(LOGGED_IN);
        assert!(!values.signed_out);
        assert_eq!(
            values.viewer,
            Some(Viewer {
                pk: Pk::new(1_234_567_890),
                username: "some.viewer".into(),
                fbid: "17841400000000001".into(),
                face: Face {
                    full_name: Some("Some Viewer".into()),
                    biography: None,
                    picture: Some("https://example.invalid/a.jpg".into()),
                },
            })
        );
        assert_eq!(
            values.site,
            Some(Site {
                revision: "1000000001".into(),
                hsi: "7000000000000000001".into(),
                haste_session: "20000.HYP:instagram_web_pkg.2.1...0".into(),
                spin_r: "1000000001".into(),
                spin_b: "trunk".into(),
                spin_t: "1790000001".into(),
            })
        );
        assert_eq!(
            values.lsd.as_ref().map(Secret::expose),
            Some("lsdTokenAAAAAAAAAAAAAA")
        );
        assert_eq!(
            values.relay_dtsg.as_ref().map(Secret::expose),
            Some("relay:token:one")
        );
        assert_eq!(
            values.session_dtsg.as_ref().map(Secret::expose),
            Some("session:token:one")
        );
        assert_eq!(
            values.bloks_version.as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        assert_eq!(
            values.device_id.as_ref().map(Secret::expose),
            Some("0A1B2C3D-0000-4000-8000-00000000000F")
        );
        assert_eq!(values.web_session, None);
    }

    #[test]
    fn a_device_id_is_letters_digits_and_dashes() {
        assert!(device_id("0A1B2C3D-0000-4000-8000-00000000000F").is_some());
        for wrong in ["", "a b", "a\"b", &"a".repeat(65)] {
            assert_eq!(device_id(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn the_first_site_data_is_the_one_read() {
        let site = PageValues::parse(LOGGED_IN).site.unwrap();
        assert_eq!(site.spin_t, "1790000001");
    }

    #[test]
    fn a_logged_out_document_has_no_viewer_and_no_relay_token() {
        let logged_out = concat!(
            r#"{"define":[["PolarisViewer",[],{"data":null,"id":null},1508],"#,
            r#"["DTSGInitialData",[],{},258],"#,
            r#"["DTSGInitData",[],{"token":"session:token","async_get_token":"async"},3515],"#,
            r#"["LSD",[],{"token":"lsd"},323]]}"#
        );
        let values = PageValues::parse(logged_out);
        assert!(values.signed_out);
        assert_eq!(values.viewer, None);
        assert!(values.relay_dtsg.is_none());
        assert_eq!(values.lsd.as_ref().map(Secret::expose), Some("lsd"));
        assert!(values.session_dtsg.is_some());
    }

    #[test]
    fn a_missing_value_stays_missing() {
        let values = PageValues::parse(r#"["LSD",[],{"token":"only"},323]"#);
        assert!(!values.signed_out, "no viewer defined says nothing");
        assert!(values.relay_dtsg.is_none());
        assert!(values.session_dtsg.is_none());
        assert!(values.site.is_none());
        assert!(values.viewer.is_none());
        assert!(values.bloks_version.is_none());

        let partial = r#"["SiteData",[],{"client_revision":1,"hsi":"2"},317]"#;
        assert!(PageValues::parse(partial).site.is_none());
    }

    #[test]
    fn a_definition_cut_short_is_absent() {
        let cut = r#"["PolarisViewer",[],{"data":{"id":"1234567890","username":"some.vi"#;
        assert!(PageValues::parse(cut).viewer.is_none());
        assert!(PageValues::parse("").viewer.is_none());
    }

    #[test]
    fn a_viewer_id_written_as_a_number_is_read() {
        let viewer = r#"["PolarisViewer",[],{"data":{"username":"v","fbid":17841400000000001},"id":1234567890},1]"#;
        let viewer = PageValues::parse(viewer).viewer.unwrap();
        assert_eq!(viewer.pk, Pk::new(1_234_567_890));
        assert_eq!(viewer.fbid, "17841400000000001");
    }

    #[test]
    fn each_definition_is_read_from_its_own_text() {
        let viewer = concat!(
            r#"["PolarisViewer",[],{"data":{"username":"v","fbid":"17841400000000001"},"id":"1234567890"},1],"#,
            r#"["SiteData",[],{"client_revision":1,"hsi":"2","haste_session":"3","__spin_r":1,"__spin_b":"trunk","__spin_t":222},317]"#
        );
        let site = r#"["SiteData",[],{"client_revision":1,"hsi":"2","haste_session":"3","__spin_r":1,"__spin_b":"trunk","__spin_t":111},317]"#;
        let values = PageValues::from_definitions(|name| match name {
            "PolarisViewer" => Some(viewer),
            "SiteData" => Some(site),
            _ => None,
        });
        assert_eq!(values.viewer.unwrap().username, "v");
        assert_eq!(values.site.unwrap().spin_t, "111");
        assert!(values.lsd.is_none());
    }

    #[test]
    fn the_tokens_are_not_printed() {
        let printed = format!("{:?}", PageValues::parse(LOGGED_IN));
        for token in [
            "lsdToken",
            "relay:token",
            "session:token",
            "async:token",
            "0A1B2C3D",
        ] {
            assert!(!printed.contains(token), "{printed}");
        }
    }

    #[test]
    fn a_web_session_id_is_three_segments_of_letters_and_digits() {
        assert_eq!(
            web_session_id("abc123:def456:ghi789"),
            Some("abc123:def456:ghi789")
        );
        for wrong in [
            "",
            "abc123:def456",
            "abc123:def456:ghi789:jkl012",
            "abc123::ghi789",
            "abc123:def 56:ghi789",
            "abc123:def456:ghi789\n",
        ] {
            assert_eq!(web_session_id(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn a_count_of_touch_points_is_one_to_three_digits() {
        for right in ["0", "20", "256"] {
            assert_eq!(touch_points(right), Some(right));
        }
        for wrong in ["", "1000", "-1", "2.5", " 20", "twenty", "NaN"] {
            assert_eq!(touch_points(wrong), None, "{wrong:?}");
        }
    }

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

        #[test]
        fn parsing_page_values_never_panics_on_any_document(
            document in prop_oneof![
                any::<String>(),
                (prop::sample::select(&DEFINED[..]), any::<String>())
                    .prop_map(|(name, tail)| format!("{}{tail}", marker(name))),
            ],
        ) {
            let _ = PageValues::parse(&document);
        }

        #[test]
        fn a_count_of_touch_points_is_taken_only_as_digits(value in any::<String>()) {
            let taken = touch_points(&value);
            prop_assert!(taken.is_none_or(|t| (1..=3).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_digit())));
        }
    }
}
