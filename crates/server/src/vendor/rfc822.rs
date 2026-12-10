#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timestamp {
    pub epoch_secs: i64,
    pub utc_offset_secs: i32,
}

impl Timestamp {
    pub fn utc(epoch_secs: i64) -> Self {
        Self {
            epoch_secs,
            utc_offset_secs: 0,
        }
    }

    pub fn new(epoch_secs: i64, utc_offset_secs: i32) -> Self {
        Self {
            epoch_secs,
            utc_offset_secs,
        }
    }
}

const DAY_NAMES: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTH_NAMES: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (y + i64::from(m <= 2), m, d)
}

pub fn to_rfc822(timestamp: Timestamp) -> String {
    let local = timestamp.epoch_secs + i64::from(timestamp.utc_offset_secs);
    let days = local.div_euclid(86_400);
    let secs = local.rem_euclid(86_400);

    let (year, month, day) = civil_from_days(days);
    let weekday = (days.rem_euclid(7) + 4).rem_euclid(7) as usize;

    let (hour, minute, second) = (secs / 3600, (secs % 3600) / 60, secs % 60);

    let offset = timestamp.utc_offset_secs;
    let sign = if offset < 0 { '-' } else { '+' };
    let offset_abs = offset.unsigned_abs();
    let (offset_hours, offset_minutes) = (offset_abs / 3600, (offset_abs % 3600) / 60);

    format!(
        "{}, {:02} {} {} {:02}:{:02}:{:02} {}{:02}{:02}",
        DAY_NAMES[weekday],
        day,
        MONTH_NAMES[(month - 1) as usize],
        year,
        hour,
        minute,
        second,
        sign,
        offset_hours,
        offset_minutes
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_activesupport_on_known_instants() {
        for (epoch, expected) in [
            (1_704_412_800, "Fri, 05 Jan 2024 00:00:00 +0000"),
            (1_730_418_440, "Thu, 31 Oct 2024 23:47:20 +0000"),
            (951_825_600, "Tue, 29 Feb 2000 12:00:00 +0000"),
            (0, "Thu, 01 Jan 1970 00:00:00 +0000"),
            (2_147_483_647, "Tue, 19 Jan 2038 03:14:07 +0000"),
            (946_684_799, "Fri, 31 Dec 1999 23:59:59 +0000"),
            (1_725_872_949, "Mon, 09 Sep 2024 09:09:09 +0000"),
            (4_107_542_400, "Mon, 01 Mar 2100 00:00:00 +0000"),
        ] {
            assert_eq!(to_rfc822(Timestamp::utc(epoch)), expected);
        }
    }

    #[test]
    fn handles_pre_epoch_instants() {
        assert_eq!(
            to_rfc822(Timestamp::utc(-14_182_940)),
            "Sun, 20 Jul 1969 20:17:40 +0000"
        );
    }

    #[test]
    fn renders_local_time_with_its_offset() {
        let instant = 1_730_418_440;
        for (offset, expected) in [
            (-4 * 3600, "Thu, 31 Oct 2024 19:47:20 -0400"),
            (5 * 3600 + 1800, "Fri, 01 Nov 2024 05:17:20 +0530"),
            (13 * 3600 + 2700, "Fri, 01 Nov 2024 13:32:20 +1345"),
            (0, "Thu, 31 Oct 2024 23:47:20 +0000"),
            (3600, "Fri, 01 Nov 2024 00:47:20 +0100"),
        ] {
            assert_eq!(to_rfc822(Timestamp::new(instant, offset)), expected);
        }
    }

    #[test]
    fn covers_every_month_and_weekday_name() {
        let months: Vec<String> = (0..12)
            .map(|m| {
                let epoch = [
                    1_704_067_200,
                    1_706_745_600,
                    1_709_251_200,
                    1_711_929_600,
                    1_714_521_600,
                    1_717_200_000,
                    1_719_792_000,
                    1_722_470_400,
                    1_725_148_800,
                    1_727_740_800,
                    1_730_419_200,
                    1_733_011_200,
                ][m];
                to_rfc822(Timestamp::utc(epoch))[8..11].to_string()
            })
            .collect();
        assert_eq!(
            months,
            ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
        );

        let weekdays: Vec<String> = (0..7)
            .map(|d| to_rfc822(Timestamp::utc(1_704_067_200 + d * 86_400))[0..3].to_string())
            .collect();
        assert_eq!(weekdays, ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]);
    }
}
