//! Server maintenance as the server itself announces it in its status answer
//! (Doteuu_Core `SERVER_ADDONS.md` §2.3, field `dotMaintenance`).
//!
//! The answer carries the server's own clock, so the times are shifted to this PC's clock once
//! and the time left is right even when the PC clock is wrong.

use crate::notices::parse_timestamp;

/// An announced maintenance is shown this long before it starts
const SHOW_AHEAD: i64 = 24 * 3600;
const MAX_MESSAGE: usize = 500;

/// Times are Unix seconds on this PC's clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Maintenance {
    pub emergency: bool,
    pub starts_at: i64,
    /// `None`: the admin has not said when it ends
    pub ends_at: Option<i64>,
    pub message: Option<String>,
}

impl Maintenance {
    pub fn parse(value: &serde_json::Value, now: i64) -> Option<Self> {
        if value.get("schemaVersion")?.as_u64()? != 1 {
            return None;
        }
        let text = |key: &str| value.get(key).and_then(|v| v.as_str());
        let time = |key: &str| text(key).and_then(parse_timestamp);
        let shift = now - time("now")?;
        let starts_at = match text("state")? {
            // already running whatever the start time says
            "active" => time("startsAt").map_or(now, |t| (t + shift).min(now)),
            "upcoming" => time("startsAt")? + shift,
            _ => return None,
        };
        let message: String = crate::status::strip_formatting(text("message").unwrap_or(""))
            .chars()
            .filter(|c| *c == '\n' || !c.is_control())
            .take(MAX_MESSAGE)
            .collect();
        Some(Self {
            emergency: text("kind") == Some("emergency"),
            starts_at,
            ends_at: time("endsAt").map(|t| t + shift),
            message: Some(message.trim().to_owned()).filter(|m| !m.is_empty()),
        })
    }

    pub fn is_over(&self, now: i64) -> bool {
        self.ends_at.is_some_and(|t| t <= now)
    }

    pub fn is_active(&self, now: i64) -> bool {
        self.starts_at <= now && !self.is_over(now)
    }

    /// Worth showing: running, or starting within a day
    pub fn is_shown(&self, now: i64) -> bool {
        !self.is_over(now) && self.starts_at - now <= SHOW_AHEAD
    }

    pub fn title(&self, now: i64) -> String {
        let kind = if self.emergency { "긴급 점검" } else { "정기 점검" };
        format!("{kind} {}", if self.is_active(now) { "중" } else { "예정" })
    }

    /// `32분 남았어요 · 14:30에 끝날 예정`
    pub fn timing(&self, now: i64) -> String {
        if self.is_active(now) {
            return match self.ends_at {
                Some(end) => format!("{} 남았어요 · {}에 끝날 예정이에요", span(end - now), clock(end, now)),
                None => "끝나는 시각은 아직 정해지지 않았어요".into(),
            };
        }
        let length = match self.ends_at {
            Some(end) => format!(" · {} 동안", span(end - self.starts_at)),
            None => String::new(),
        };
        format!("{}에 시작해요 · {} 뒤{length}", clock(self.starts_at, now), span(self.starts_at - now))
    }

    /// Short form for the server list
    pub fn short(&self, now: i64) -> String {
        match self.ends_at {
            Some(end) => format!("점검 중 · {}", span(end - now)),
            None => "점검 중".into(),
        }
    }

    /// Seconds until the text on screen changes
    pub fn next_change(&self, now: i64) -> u64 {
        let until = if self.is_active(now) { self.ends_at.map(|t| t - now) } else { Some(self.starts_at - now) };
        match until {
            Some(t) if t <= 601 => 1,
            Some(t) => ((t % 60) as u64 + 1).min(60),
            None => 60,
        }
    }
}

/// Seconds count only in the last ten minutes
fn span(secs: i64) -> String {
    let secs = secs.max(0);
    if secs < 600 {
        return match (secs / 60, secs % 60) {
            (0, s) => format!("{s}초"),
            (m, 0) => format!("{m}분"),
            (m, s) => format!("{m}분 {s}초"),
        };
    }
    let minutes = (secs + 59) / 60;
    let (d, h, m) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    let parts: Vec<String> = [(d, "일"), (h, "시간"), (m, "분")].into_iter().filter(|(n, _)| *n > 0).take(2).map(|(n, unit)| format!("{n}{unit}")).collect();
    parts.join(" ")
}

/// `14:30`, or `1월 2일 05:00` when it is not today. To the nearest minute: the way through the
/// network shifts the server's times by a second or two, and 14:29:58 must not become 14:29.
fn clock(at: i64, now: i64) -> String {
    let t = local(at + 30);
    let time = format!("{:02}:{:02}", t.hour, t.minute);
    if (t.month, t.day) == { let n = local(now); (n.month, n.day) } { time } else { format!("{}월 {}일 {time}", t.month, t.day) }
}

struct Local {
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
}

/// This PC's local date and time
#[cfg(windows)]
fn local(at: i64) -> Local {
    use windows_sys::Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
    };
    let ticks = (at.max(0) as u64 + 11_644_473_600) * 10_000_000;
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    // SAFETY: SYSTEMTIME is plain integers, so all zeros is a valid value.
    let (mut utc, mut out): (SYSTEMTIME, SYSTEMTIME) = unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
    // SAFETY: every pointer is to a live local value; a null time zone means the current one.
    unsafe {
        if FileTimeToSystemTime(&file, &mut utc) == 0 || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut out) == 0 {
            out = utc;
        }
    }
    Local { month: out.wMonth.into(), day: out.wDay.into(), hour: out.wHour.into(), minute: out.wMinute.into() }
}

#[cfg(unix)]
fn local(at: i64) -> Local {
    // SAFETY: `tm` is plain data and localtime_r only writes into it.
    let out = unsafe {
        let mut out: libc::tm = std::mem::zeroed();
        let at = at as libc::time_t;
        libc::localtime_r(&at, &mut out);
        out
    };
    Local { month: out.tm_mon as u32 + 1, day: out.tm_mday as u32, hour: out.tm_hour as u32, minute: out.tm_min as u32 }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_798_880_400;

    fn parse(extra: &str) -> Option<Maintenance> {
        // the server clock says 05:10, whatever this PC says
        let json = format!(r#"{{"schemaVersion":1,"now":"2027-01-02T05:10:00Z",{extra}}}"#);
        Maintenance::parse(&serde_json::from_str(&json).unwrap(), NOW)
    }

    #[test]
    fn the_time_left_does_not_depend_on_this_pcs_clock() {
        let m = parse(r#""state":"active","kind":"emergency","startsAt":"2027-01-02T05:00:00Z","endsAt":"2027-01-02T05:42:00Z","message":"§c월드를 고치고 있어요.\u0007""#).unwrap();
        assert!(m.is_active(NOW) && m.is_shown(NOW));
        assert_eq!(m.title(NOW), "긴급 점검 중");
        assert!(m.timing(NOW).starts_with("32분 남았어요 · "), "{}", m.timing(NOW));
        assert_eq!(m.short(NOW + 31 * 60), "점검 중 · 1분");
        assert_eq!(m.message.as_deref(), Some("월드를 고치고 있어요."));
        assert!(m.is_over(NOW + 32 * 60));
        assert_eq!((m.next_change(NOW), m.next_change(NOW + 1900)), (1, 1));
    }

    #[test]
    fn a_slow_answer_does_not_move_the_end_by_a_minute() {
        let end = NOW + 32 * 60;
        let exact = clock(end, NOW);
        // every time zone is a whole number of quarter hours away from UTC
        assert!(["02", "17", "32", "47"].iter().any(|m| exact.ends_with(m)), "{exact}");
        assert_eq!((clock(end - 2, NOW), clock(end + 2, NOW)), (exact.clone(), exact));
    }

    #[test]
    fn no_end_and_an_upcoming_one() {
        let m = parse(r#""state":"active","kind":"new-kind","startsAt":"2027-01-02T05:00:00Z","endsAt":null"#).unwrap();
        assert_eq!((m.title(NOW).as_str(), m.short(NOW).as_str()), ("정기 점검 중", "점검 중"));
        assert!(m.timing(NOW).contains("아직 정해지지"));
        let m = parse(r#""state":"upcoming","kind":"scheduled","startsAt":"2027-01-02T07:20:00Z","endsAt":"2027-01-02T07:50:00Z""#).unwrap();
        assert_eq!(m.title(NOW), "정기 점검 예정");
        assert!(m.timing(NOW).ends_with("에 시작해요 · 2시간 10분 뒤 · 30분 동안"), "{}", m.timing(NOW));
        // it starts by itself when the time comes
        assert!(m.is_active(NOW + 2 * 3600 + 600));
        assert!(!m.is_shown(NOW - 2 * 86_400));
    }

    #[test]
    fn unknown_forms_are_ignored() {
        assert!(parse(r#""state":"paused","startsAt":"2027-01-02T05:00:00Z""#).is_none());
        assert!(parse(r#""state":"upcoming""#).is_none());
        assert!(Maintenance::parse(&serde_json::json!({ "schemaVersion": 2, "state": "active" }), NOW).is_none());
        assert!(Maintenance::parse(&serde_json::json!("x"), NOW).is_none());
    }
}
