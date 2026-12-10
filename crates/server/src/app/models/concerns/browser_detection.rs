use std::sync::OnceLock;

use regex::Regex;

pub const USER_AGENT_SIZE_LIMIT: usize = 2048;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("user_agent cannot be larger than {USER_AGENT_SIZE_LIMIT} bytes; actual size is {actual}")]
pub struct Error {
    actual: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detection {
    user_agent: String,
}

impl Detection {
    pub fn new(user_agent: Option<&str>) -> Result<Self, Error> {
        let user_agent = user_agent.unwrap_or_default();
        if user_agent.len() >= USER_AGENT_SIZE_LIMIT {
            return Err(Error {
                actual: user_agent.len(),
            });
        }
        Ok(Self {
            user_agent: user_agent.to_owned(),
        })
    }

    pub fn browser(&self) -> &'static str {
        browser_id(&self.user_agent)
    }

    pub fn platform(&self) -> &'static str {
        platform_id(&self.user_agent)
    }

    pub fn mobile(&self) -> bool {
        detect_mobile(&self.user_agent) && !self.tablet()
    }

    pub fn tablet(&self) -> bool {
        self.user_agent.contains("iPad")
            || (self.platform() == "android" && !detect_mobile(&self.user_agent))
            || surface(&self.user_agent)
            || playbook(&self.user_agent)
    }
}

pub fn normalize_user_agent(user_agent: Option<&str>) -> String {
    user_agent.unwrap_or_default().to_owned()
}

type BrowserCheck = (&'static str, fn(&str) -> bool);

pub fn browser_id(user_agent: &str) -> &'static str {
    let checks: &[BrowserCheck] = &[
        ("nokia", |ua| ua.contains("S40OviBrowser")),
        ("uc_browser", |ua| ua.contains("UCBrowser")),
        ("phantom_js", |ua| ua.contains("PhantomJS")),
        ("blackberry", |ua| {
            ua.contains("BlackBerry") || ua.contains("BB10")
        }),
        ("opera", |ua| ua.contains("Opera") || ua.contains("OPR/")),
        ("edge", edge),
        ("ie", internet_explorer),
        ("firefox", |ua| {
            ua.contains("Firefox") || ua.contains("FxiOS")
        }),
        ("otter", |ua| ua.contains("Otter")),
        ("epiphany", |ua| ua.contains("Epiphany")),
        ("facebook", |ua| ua.contains("FBAV") || ua.contains("FBAN")),
        ("instagram", |ua| ua.contains("Instagram")),
        ("snapchat", |ua| ua.contains("Snapchat")),
        ("weibo", |ua| contains_ci(ua, "__weibo__")),
        ("micro_messenger", |ua| contains_ci(ua, "MicroMessenger")),
        ("qq", qq),
        ("alipay", |ua| contains_ci(ua, "AlipayClient")),
        ("electron", |ua| ua.contains("Electron")),
        ("yandex", |ua| ua.contains("YaBrowser")),
        ("sputnik", |ua| ua.contains("SputnikBrowser")),
        ("duckduckgo", |ua| ua.contains("DuckDuckGo")),
        ("samsung_browser", |ua| ua.contains("SamsungBrowser")),
        ("huawei_browser", |ua| contains_ci(ua, "HuaweiBrowser")),
        ("miui_browser", |ua| ua.contains("MiuiBrowser")),
        ("maxthon", |ua| contains_ci(ua, "Maxthon")),
        ("sougou_browser", sougou),
        ("google_search_app", |ua| ua.contains("GSA")),
    ];
    for (id, matches) in checks {
        if matches(user_agent) {
            return id;
        }
    }
    if (user_agent.contains("Chrome") || user_agent.contains("CriOS"))
        && !matches_regex(user_agent, r"PhantomJS|FxiOS|ArchiveBot")
    {
        return "chrome";
    }
    if user_agent.contains("Safari")
        && platform_id(user_agent) != "linux"
        && !user_agent.contains("PhantomJS")
        && !user_agent.contains("FxiOS")
    {
        return "safari";
    }
    "unknown_browser"
}

pub fn platform_id(user_agent: &str) -> &'static str {
    if user_agent.contains("AdobeAIR") {
        "adobe_air"
    } else if user_agent.contains("CrOS") {
        "chrome_os"
    } else if user_agent.contains("Windows CE") {
        "windows_mobile"
    } else if user_agent.contains("Windows Phone") {
        "windows_phone"
    } else if user_agent.contains("Android") && !user_agent.contains("KAIOS") {
        "android"
    } else if user_agent.contains("BB10") || user_agent.contains("BlackBerry") {
        "blackberry"
    } else if matches_regex(user_agent, r"iPhone|iPad|iPod|CriOS") {
        "ios"
    } else if user_agent.contains("Mac") {
        "mac"
    } else if user_agent.contains("KAIOS") {
        "kai_os"
    } else if user_agent.contains("Firefox")
        && !matches_regex(user_agent, r"Android|Linux|BlackBerry|Windows|Mac")
    {
        "firefox_os"
    } else if user_agent.contains("Windows") {
        "windows"
    } else if user_agent.contains("Linux") {
        "linux"
    } else {
        "unknown_platform"
    }
}

fn contains_ci(value: &str, needle: &str) -> bool {
    value
        .to_ascii_lowercase()
        .contains(&needle.to_ascii_lowercase())
}

fn edge(user_agent: &str) -> bool {
    matches_regex(user_agent, r"(?:Edge|Edg|EdgiOS|EdgA)/[\d.]+|Trident/8")
}

fn internet_explorer(user_agent: &str) -> bool {
    (user_agent.contains("MSIE") && !user_agent.contains("Opera"))
        || matches_regex(user_agent, r"Trident/.*?; rv:")
}

fn qq(user_agent: &str) -> bool {
    matches_regex_ci(user_agent, r"QQ/|QQBrowser")
}

fn sougou(user_agent: &str) -> bool {
    contains_ci(user_agent, "SogouMobileBrowser") || matches_regex(user_agent, r"\bSE\b")
}

fn surface(user_agent: &str) -> bool {
    user_agent.contains("Windows NT 6.2")
        && user_agent.contains("ARM")
        && user_agent.contains("Touch")
}

fn playbook(user_agent: &str) -> bool {
    matches_regex(user_agent, r"PlayBook.*?RIM Tablet")
}

fn detect_mobile(user_agent: &str) -> bool {
    if user_agent.contains("PlayStation Portable") || matches_regex_ci(user_agent, r"zunewp7|crios")
    {
        return true;
    }
    matches_regex_ci(
        user_agent,
        r"(android|bb\d+|meego).+mobile|avantgo|bada/|blackberry|blazer|compal|elaine|fennec|hiptop|iemobile|ip(hone|od)|iris|kindle|lge |maemo|midp|mmp|mobile.+firefox|netfront|opera m(ob|in)i|palm( os)?|phone|p(ixi|re)/|plucker|pocket|psp|series(4|6)0|symbian|treo|up\.(browser|link)|vodafone|wap|windows ce|xda|xiino",
    ) || matches_regex_ci(
        &user_agent.chars().take(4).collect::<String>(),
        r"1207|6310|6590|3gso|4thp|50[1-6]i|770s|802s|a wa|abac|ac(er|oo|s-)|ai(ko|rn)|al(av|ca|co)|amoi|an(ex|ny|yw)|aptu|ar(ch|go)|as(te|us)|attw|au(di|-m|r |s )|avan|be(ck|ll|nq)|bi(lb|rd)|bl(ac|az)|br(e|v)w|bumb|bw-(n|u)|c55/|capi|ccwa|cdm-|cell|chtm|cldc|cmd-|co(mp|nd)|craw|da(it|ll|ng)|dbte|dc-s|devi|dica|dmob|do(c|p)o|ds(12|-d)|el(49|ai)|em(l2|ul)|er(ic|k0)|esl8|ez([4-7]0|os|wa|ze)|fetc|fly(-|_)|g1 u|g560|gene|gf-5|g-mo|go(\.w|od)|gr(ad|un)|haie|hcit|hd-(m|p|t)|hei-|hi(pt|ta)|hp( i|ip)|hs-c|ht(c(-| |_|a|g|p|s|t)|tp)|hu(aw|tc)|i-(20|go|ma)|i230|iac( |-|/)|ibro|idea|ig01|ikom|im1k|inno|ipaq|iris|ja(t|v)a|jbro|jemu|jigs|kddi|keji|kgt( |/)|klon|kpt |kwc-|kyo(c|k)|le(no|xi)|lg( g|/(k|l|u)|50|54|-[a-w])|libw|lynx|m1-w|m3ga|m50/|ma(te|ui|xo)|mc(01|21|ca)|m-cr|me(rc|ri)|mi(o8|oa|ts)|mmef|mo(01|02|bi|de|do|t(-| |o|v)|zz)|mt(50|p1|v )|mwbp|mywa|n10[0-2]|n20[2-3]|n30(0|2)|n50(0|2|5)|n7(0(0|1)|10)|ne((c|m)-|on|tf|wf|wg|wt)|nok(6|i)|nzph|o2im|op(ti|wv)|oran|owg1|p800|pan(a|d|t)|pdxg|pg(13|-([1-8]|c))|phil|pire|pl(ay|uc)|pn-2|po(ck|rt|se)|prox|psio|pt-g|qa-a|qc(07|12|21|32|60|-[2-7]|i-)|qtek|r380|r600|raks|rim9|ro(ve|zo)|s55/|sa(ge|ma|mm|ms|ny|va)|sc(01|h-|oo|p-)|sdk/|se(c(-|0|1)|47|mc|nd|ri)|sgh-|shar|sie(-|m)|sk-0|sl(45|id)|sm(al|ar|b3|it|t5)|so(ft|ny)|sp(01|h-|v-|v )|sy(01|mb)|t2(18|50)|t6(00|10|18)|ta(gt|lk)|tcl-|tdg|tel(i|m)|tim-|t-mo|to(pl|sh)|ts(70|m-|m3|m5)|tx-9|up(\.b|g1|si)|utst|v400|v750|veri|vi(rg|te)|vk(40|5[0-3]|-v)|vm40|voda|vulc|vx(52|53|60|61|70|80|81|83|85|98)|w3c(-| )|webc|whit|wi(g |nc|nw)|wmlb|wonu|x700|yas-|your|zeto|zte-",
    )
}

fn matches_regex(value: &str, pattern: &'static str) -> bool {
    static CACHE: OnceLock<std::sync::Mutex<std::collections::HashMap<&'static str, Regex>>> =
        OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let mut cache = cache.lock().expect("regex cache");
    cache
        .entry(pattern)
        .or_insert_with(|| Regex::new(pattern).expect("browser regex"))
        .is_match(value)
}

fn matches_regex_ci(value: &str, pattern: &'static str) -> bool {
    static CACHE: OnceLock<std::sync::Mutex<std::collections::HashMap<&'static str, Regex>>> =
        OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let mut cache = cache.lock().expect("regex cache");
    cache
        .entry(pattern)
        .or_insert_with(|| Regex::new(&format!("(?i:{pattern})")).expect("browser regex"))
        .is_match(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detection_matches_browser_gem_6_2_0() {
        for (user_agent, browser) in [
            ("S40OviBrowser/1", "nokia"),
            ("UCBrowser/1", "uc_browser"),
            ("PhantomJS/1", "phantom_js"),
            ("BlackBerry", "blackberry"),
            ("Opera", "opera"),
            ("Edg/120.0", "edge"),
            ("MSIE 10.0", "ie"),
            ("Firefox/1", "firefox"),
            ("Otter", "otter"),
            ("Epiphany", "epiphany"),
            ("FBAV", "facebook"),
            ("Instagram", "instagram"),
            ("Snapchat", "snapchat"),
            ("__weibo__", "weibo"),
            ("MicroMessenger QQ/1", "micro_messenger"),
            ("QQ/1", "qq"),
            ("AlipayClient", "alipay"),
            ("Electron", "electron"),
            ("YaBrowser", "yandex"),
            ("SputnikBrowser", "sputnik"),
            ("DuckDuckGo", "duckduckgo"),
            ("SamsungBrowser", "samsung_browser"),
            ("HuaweiBrowser", "huawei_browser"),
            ("MiuiBrowser", "miui_browser"),
            ("Maxthon", "maxthon"),
            ("SogouMobileBrowser", "sougou_browser"),
            ("GSA", "google_search_app"),
            ("Chrome/1 Safari/1", "chrome"),
            ("Mozilla/5.0 (Macintosh) Safari/1", "safari"),
            ("unknown", "unknown_browser"),
        ] {
            let detection = Detection::new(Some(user_agent)).unwrap();
            assert_eq!(detection.browser(), browser, "{user_agent}");
        }
        for (user_agent, platform, mobile, tablet) in [
            ("BlackBerry", "blackberry", true, false),
            ("Firefox/1", "firefox_os", false, false),
            ("SamsungBrowser", "unknown_platform", true, false),
            ("HuaweiBrowser", "unknown_platform", true, false),
            ("Mozilla/5.0 (Macintosh)", "mac", false, false),
            ("Mozilla/5.0 (iPhone)", "ios", true, false),
            ("Mozilla/5.0 (iPad)", "ios", false, true),
            ("Android 14; Pixel Build/X", "android", false, true),
            ("Android 14; Mobile", "android", true, false),
            ("Windows NT 6.2; ARM; Touch", "windows", false, true),
            ("PlayBook; RIM Tablet", "unknown_platform", false, true),
        ] {
            let detection = Detection::new(Some(user_agent)).unwrap();
            assert_eq!(detection.platform(), platform, "{user_agent}");
            assert_eq!(detection.mobile(), mobile, "{user_agent}");
            assert_eq!(detection.tablet(), tablet, "{user_agent}");
        }
        assert!(Detection::new(Some(&"x".repeat(2047))).is_ok());
        assert!(Detection::new(Some(&"x".repeat(2048))).is_err());
        assert_eq!(normalize_user_agent(None), "");
    }
}
