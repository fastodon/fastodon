pub use mastodon_data::distance_in_words_data::*;

pub const MINUTES_IN_YEAR: i64 = 525_600;
pub const MINUTES_IN_QUARTER_YEAR: i64 = 131_400;
pub const MINUTES_IN_THREE_QUARTERS_YEAR: i64 = 394_200;

fn lookup(locale: &str, key: &str, category: &str) -> Option<&'static str> {
    crate::vendor::i18n::lookup_plural(DISTANCE_IN_WORDS, locale, key, category)
}

fn translate(locale: &str, key: &str, count: i64) -> String {
    let category = crate::vendor::i18n_pluralization::key(locale, count);
    let text = lookup(locale, key, category)
        .or_else(|| lookup(locale, key, "other"))
        .or_else(|| {
            lookup(
                "en",
                key,
                crate::vendor::i18n_pluralization::key("en", count),
            )
        })
        .or_else(|| lookup("en", key, "other"))
        .unwrap_or_default();
    let count = count.to_string();
    crate::vendor::i18n::interpolate(text, &[("count", count.as_str())])
}

fn half_a_minute(locale: &str) -> String {
    lookup(locale, "half_a_minute", "other")
        .or_else(|| lookup("en", "half_a_minute", "other"))
        .unwrap_or_default()
        .to_owned()
}

fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn round_half_up(value: f64) -> i64 {
    if value < 0.0 {
        -((-value) + 0.5).floor() as i64
    } else {
        (value + 0.5).floor() as i64
    }
}

pub fn distance_of_time_in_words(
    from: chrono::NaiveDateTime,
    to: chrono::NaiveDateTime,
    include_seconds: bool,
    locale: &str,
) -> String {
    use chrono::Datelike;

    let (from, to) = if from > to { (to, from) } else { (from, to) };
    let seconds = (to - from).num_milliseconds() as f64 / 1000.0;
    let distance_in_minutes = round_half_up(seconds / 60.0);
    let distance_in_seconds = round_half_up(seconds);

    match distance_in_minutes {
        0..=1 => {
            if !include_seconds {
                return if distance_in_minutes == 0 {
                    translate(locale, "less_than_x_minutes", 1)
                } else {
                    translate(locale, "x_minutes", distance_in_minutes)
                };
            }
            match distance_in_seconds {
                0..=4 => translate(locale, "less_than_x_seconds", 5),
                5..=9 => translate(locale, "less_than_x_seconds", 10),
                10..=19 => translate(locale, "less_than_x_seconds", 20),
                20..=39 => half_a_minute(locale),
                40..=59 => translate(locale, "less_than_x_minutes", 1),
                _ => translate(locale, "x_minutes", 1),
            }
        }
        2..=44 => translate(locale, "x_minutes", distance_in_minutes),
        45..=89 => translate(locale, "about_x_hours", 1),
        90..=1439 => translate(
            locale,
            "about_x_hours",
            round_half_up(distance_in_minutes as f64 / 60.0),
        ),
        1440..=2519 => translate(locale, "x_days", 1),
        2520..=43199 => translate(
            locale,
            "x_days",
            round_half_up(distance_in_minutes as f64 / 1440.0),
        ),
        43200..=86399 => translate(
            locale,
            "about_x_months",
            round_half_up(distance_in_minutes as f64 / 43200.0),
        ),
        86400..=525599 => translate(
            locale,
            "x_months",
            round_half_up(distance_in_minutes as f64 / 43200.0),
        ),
        _ => {
            let mut from_year = from.year();
            if from.month() >= 3 {
                from_year += 1;
            }
            let mut to_year = to.year();
            if to.month() < 3 {
                to_year -= 1;
            }
            let leap_years = if from_year > to_year {
                0
            } else {
                (from_year..=to_year).filter(|year| is_leap(*year)).count() as i64
            };
            let minutes_with_offset = distance_in_minutes - leap_years * 1440;
            let remainder = minutes_with_offset.rem_euclid(MINUTES_IN_YEAR);
            let distance_in_years = minutes_with_offset.div_euclid(MINUTES_IN_YEAR);
            if remainder < MINUTES_IN_QUARTER_YEAR {
                translate(locale, "about_x_years", distance_in_years)
            } else if remainder < MINUTES_IN_THREE_QUARTERS_YEAR {
                translate(locale, "over_x_years", distance_in_years)
            } else {
                translate(locale, "almost_x_years", distance_in_years + 1)
            }
        }
    }
}

pub fn distance_of_time_in_words_to_now(
    from: chrono::NaiveDateTime,
    now: chrono::NaiveDateTime,
    locale: &str,
) -> String {
    distance_of_time_in_words(from, now, false, locale)
}
