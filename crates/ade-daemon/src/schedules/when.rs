//! When a schedule runs. Only the clock on the wall counts, in one time zone.

use jiff::civil::{Date, Time, Weekday};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use serde::{Deserialize, Serialize};

use crate::codehosts::What;

const EVERY: [i8; 7] = [1, 2, 3, 4, 6, 8, 12];
/// More missed times than this are only counted up to here.
const MAX_MISSED: usize = 1_000;
/// Days to look ahead. Each week has at least one day of a schedule.
const AHEAD: usize = 9;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum When {
    /// 0 is Monday.
    Days { days: Vec<i8>, at: String },
    /// Counted from midnight.
    Hours { every: i8, minute: i8 },
    /// Something new in a project at GitHub or GitLab.
    News {
        account: String,
        project: String,
        what: Vec<What>,
        /// Also from people outside the project.
        everyone: bool,
    },
    /// A request to this server.
    Request,
}

/// The times of a schedule in its zone.
pub struct Times {
    zone: TimeZone,
    days: Vec<Weekday>,
    at: Vec<Time>,
}

/// An error is for the user to read.
pub fn zone(name: &str) -> Result<TimeZone, String> {
    let unknown = || "ADE does not know this time zone".to_owned();
    if name.len() > 100 {
        return Err(unknown());
    }
    TimeZone::get(name).map_err(|_| unknown())
}

impl When {
    /// It has no times.
    pub fn is_event(&self) -> bool {
        matches!(self, Self::News { .. } | Self::Request)
    }

    /// An error is for the user to read.
    pub fn times(&self, zone_name: &str) -> Result<Times, String> {
        let zone = zone(zone_name)?;
        let all = [
            Weekday::Monday,
            Weekday::Tuesday,
            Weekday::Wednesday,
            Weekday::Thursday,
            Weekday::Friday,
            Weekday::Saturday,
            Weekday::Sunday,
        ];
        let (days, at) = match self {
            Self::Days { days, at } => {
                let named = all.iter().enumerate();
                let named = named.filter(|(number, _)| days.contains(&(*number as i8)));
                let named: Vec<_> = named.map(|(_, day)| *day).collect();
                if named.is_empty() || days.iter().any(|day| !(0..7).contains(day)) {
                    return Err("Choose at least one day".to_owned());
                }
                (named, vec![read(at).ok_or("Write the time as 07:00")?])
            }
            Self::Hours { every, minute } => {
                if !EVERY.contains(every) || !(0..60).contains(minute) {
                    return Err("ADE cannot run it that often".to_owned());
                }
                let hours = (0..24).step_by(*every as usize);
                let at = hours.filter_map(|hour| Time::new(hour, *minute, 0, 0).ok());
                (all.to_vec(), at.collect())
            }
            Self::News { what, .. } if what.is_empty() => {
                return Err("Choose what starts it".to_owned());
            }
            Self::News { .. } | Self::Request => (Vec::new(), Vec::new()),
        };
        Ok(Times { zone, days, at })
    }
}

fn read(at: &str) -> Option<Time> {
    let (hour, minute) = at.split_once(':')?;
    let number = |text: &str| {
        let is_plain = text.len() == 2 && text.bytes().all(|b| b.is_ascii_digit());
        is_plain.then(|| text.parse::<i8>().ok()).flatten()
    };
    Time::new(number(hour)?, number(minute)?, 0, 0).ok()
}

impl Times {
    fn date(&self, ms: i64) -> Option<Date> {
        let moment = Timestamp::from_millisecond(ms).ok()?;
        Some(moment.to_zoned_datetime(self.zone.clone()).date())
    }

    /// The moments on one day, in order. A time that the clock jumps over comes as much later, and
    /// one that comes twice is the first one.
    fn on(&self, date: Date) -> Vec<i64> {
        if !self.days.contains(&date.weekday()) {
            return Vec::new();
        }
        let moment = |time: &Time| {
            let zoned = self
                .zone
                .to_ambiguous_zoned_datetime(date.to_datetime(*time));
            Some(zoned.compatible().ok()?.timestamp().as_millisecond())
        };
        let mut all: Vec<_> = self.at.iter().filter_map(moment).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// The first time after this moment.
    pub fn next(&self, after: i64) -> Option<i64> {
        if self.at.is_empty() {
            return None;
        }
        // A time that was jumped over can land on the next day.
        let mut date = self.date(after)?.checked_sub(1.day()).ok()?;
        for _ in 0..=AHEAD {
            if let Some(found) = self.on(date).into_iter().find(|at| *at > after) {
                return Some(found);
            }
            date = date.checked_add(1.day()).ok()?;
        }
        None
    }

    /// The times from `first` to now: how many, and the last one.
    pub fn due(&self, first: i64, now: i64) -> (usize, i64) {
        let (mut count, mut last) = (1, first);
        while let Some(next) = self.next(last).filter(|next| *next <= now) {
            (count, last) = (count + 1, next);
            if count == MAX_MISSED {
                // The last one before now, without all between.
                let mut near = now - 9 * 24 * 60 * 60 * 1_000;
                near = near.max(last);
                while let Some(next) = self.next(near).filter(|next| *next <= now) {
                    (near, last) = (next, next);
                }
                break;
            }
        }
        (count, last)
    }

    /// The midnight before this moment.
    pub fn day_start(&self, ms: i64) -> i64 {
        let date = self.date(ms);
        let start = date.and_then(|date| date.to_zoned_datetime(self.zone.clone()).ok());
        start.map_or(ms, |start| start.timestamp().as_millisecond())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISBON: &str = "Europe/Lisbon";

    fn ms(text: &str) -> i64 {
        text.parse::<Timestamp>().unwrap().as_millisecond()
    }

    fn shown(ms: i64) -> String {
        Timestamp::from_millisecond(ms).unwrap().to_string()
    }

    fn after(when: &When, zone: &str, moment: &str, count: usize) -> Vec<String> {
        let times = when.times(zone).unwrap();
        let mut at = ms(moment);
        let next = |_| {
            at = times.next(at).unwrap();
            shown(at)
        };
        (0..count).map(next).collect()
    }

    fn daily(at: &str) -> When {
        When::Days {
            days: (0..7).collect(),
            at: at.to_owned(),
        }
    }

    #[test]
    fn it_should_follow_the_clock_on_the_wall() {
        // Summer time begins on 28 March 2027 in Lisbon, and ends on 31 October.
        let times = after(&daily("07:00"), LISBON, "2027-03-26T12:00:00Z", 3);
        let expected = [
            "2027-03-27T07:00:00Z",
            "2027-03-28T06:00:00Z",
            "2027-03-29T06:00:00Z",
        ];
        assert_eq!(times, expected);
        let times = after(&daily("07:00"), LISBON, "2027-10-30T12:00:00Z", 2);
        assert_eq!(times, ["2027-10-31T07:00:00Z", "2027-11-01T07:00:00Z"]);
        // The moment itself is over.
        let times = after(&daily("07:00"), LISBON, "2027-01-04T07:00:00Z", 1);
        assert_eq!(times, ["2027-01-05T07:00:00Z"]);
    }

    #[test]
    fn a_time_that_the_clock_jumps_over_should_come_later_and_once() {
        // 01:00 becomes 02:00.
        let times = after(&daily("01:30"), LISBON, "2027-03-27T12:00:00Z", 2);
        assert_eq!(times, ["2027-03-28T01:30:00Z", "2027-03-29T00:30:00Z"]);
        let hourly = When::Hours {
            every: 1,
            minute: 0,
        };
        // 01:00 on the clock is the same moment as 02:00.
        let times = after(&hourly, LISBON, "2027-03-27T23:30:00Z", 4);
        let expected = [
            "2027-03-28T00:00:00Z",
            "2027-03-28T01:00:00Z",
            "2027-03-28T02:00:00Z",
            "2027-03-28T03:00:00Z",
        ];
        assert_eq!(times, expected);
    }

    #[test]
    fn a_time_that_comes_twice_should_count_once() {
        // 02:00 becomes 01:00.
        let times = after(&daily("01:30"), LISBON, "2027-10-30T12:00:00Z", 2);
        assert_eq!(times, ["2027-10-31T00:30:00Z", "2027-11-01T01:30:00Z"]);
        let every = When::Hours {
            every: 2,
            minute: 15,
        };
        let times = after(&every, LISBON, "2027-10-30T22:00:00Z", 3);
        let expected = [
            "2027-10-30T23:15:00Z",
            "2027-10-31T02:15:00Z",
            "2027-10-31T04:15:00Z",
        ];
        assert_eq!(times, expected);
    }

    /// On some days the clock jumps at midnight, and one island once left a day out.
    #[test]
    fn strange_days_should_not_stop_it() {
        let cairo = "Africa/Cairo";
        let times = after(&daily("00:00"), cairo, "2027-04-29T12:00:00Z", 2);
        assert_eq!(times, ["2027-04-29T22:00:00Z", "2027-04-30T21:00:00Z"]);
        let apia = "Pacific/Apia";
        let times = after(&daily("12:00"), apia, "2011-12-29T20:00:00Z", 3);
        // 30 December 2011 did not exist there.
        assert_eq!(times.len(), 3);
        assert!(times.windows(2).all(|two| two[0] < two[1]), "{times:?}");
    }

    #[test]
    fn chosen_days_should_count() {
        let weekdays = When::Days {
            days: vec![0, 1, 2, 3, 4],
            at: "07:00".to_owned(),
        };
        // A Friday.
        let times = after(&weekdays, "UTC", "2027-01-01T06:00:00Z", 3);
        let expected = [
            "2027-01-01T07:00:00Z",
            "2027-01-04T07:00:00Z",
            "2027-01-05T07:00:00Z",
        ];
        assert_eq!(times, expected);
    }

    #[test]
    fn missed_times_should_be_counted() {
        let every = When::Hours {
            every: 2,
            minute: 0,
        };
        let times = every.times("UTC").unwrap();
        let first = ms("2027-01-01T02:00:00Z");
        let due = |now: &str| {
            let (count, last) = times.due(first, ms(now));
            (count, shown(last))
        };
        assert_eq!(
            due("2027-01-01T02:00:00Z"),
            (1, "2027-01-01T02:00:00Z".into())
        );
        assert_eq!(
            due("2027-01-01T03:59:00Z"),
            (1, "2027-01-01T02:00:00Z".into())
        );
        assert_eq!(
            due("2027-01-01T08:10:00Z"),
            (4, "2027-01-01T08:00:00Z".into())
        );
        assert_eq!(
            due("2028-06-01T09:10:00Z"),
            (MAX_MISSED, "2028-06-01T08:00:00Z".into())
        );
    }

    #[test]
    fn a_day_should_begin_at_midnight_there() {
        let times = daily("07:00").times("Asia/Tokyo").unwrap();
        let start = times.day_start(ms("2027-01-01T16:00:00Z"));
        assert_eq!(shown(start), "2027-01-01T15:00:00Z");
    }

    #[test]
    fn wrong_times_should_be_refused() {
        let days = |days: &[i8], at: &str| When::Days {
            days: days.to_vec(),
            at: at.to_owned(),
        };
        let hours = |every: i8, minute: i8| When::Hours { every, minute };
        for when in [
            days(&[], "07:00"),
            days(&[7], "07:00"),
            days(&[-1, 1], "07:00"),
            days(&[1], "7:00"),
            days(&[1], "24:00"),
            days(&[1], "+7:00"),
            days(&[1], "07:00:00"),
            hours(0, 0),
            hours(5, 0),
            hours(2, 60),
        ] {
            assert!(when.times("UTC").is_err(), "{when:?}");
        }
        for name in ["", "Mars/Base", "../etc/passwd", "/etc/passwd"] {
            assert!(daily("07:00").times(name).is_err(), "{name}");
        }
    }
}
