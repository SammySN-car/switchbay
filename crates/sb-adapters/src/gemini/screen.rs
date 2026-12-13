//! Gemini CLI dialogs that are visible only on screen (VT-16 follow-up).
//!
//! While Gemini shows its folder-trust question, its auth choice or the daily usage-limit
//! dialog, the window title still says `◇  Ready` (or `✦ …`) and no hook or OSC 9 fires, so
//! the screen text is the only evidence. Text is matched at the start of a row (after box
//! borders) so a model answer that quotes the phrase mid-line does not count.

const DAY_MS: i64 = 86_400_000;
const MINUTE_MS: i64 = 60_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dialog {
    FolderTrust,
    AuthChoice,
    UsageLimit {
        model: String,
        resets: Option<ResetClock>,
    },
}

/// A local wall-clock time, 24-hour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResetClock {
    pub hour: u32,
    pub minute: u32,
}

/// Find a known Gemini dialog in the visible rows.
#[must_use]
pub fn scan(rows: &[&str]) -> Option<Dialog> {
    let lines: Vec<&str> = rows.iter().map(|row| clean(row)).collect();
    if lines.iter().any(|l| {
        l.starts_with("Do you trust the files in this folder?")
            || l.starts_with("Do you trust this folder?")
    }) {
        return Some(Dialog::FolderTrust);
    }
    if lines
        .iter()
        .any(|l| l.starts_with("How would you like to authenticate"))
    {
        return Some(Dialog::AuthChoice);
    }
    let model = lines.iter().find_map(|l| {
        l.strip_prefix("Usage limit reached for ")
            .map(|rest| rest.trim_end_matches('.').trim().to_owned())
    })?;
    let resets = lines
        .iter()
        .find_map(|l| l.strip_prefix("Access resets at ").and_then(parse_clock));
    Some(Dialog::UsageLimit { model, resets })
}

fn clean(row: &str) -> &str {
    row.trim_matches(|c: char| c.is_whitespace() || matches!(c, '│' | '┃' | '║' | '|'))
}

/// Parse `5:30 AM GMT+5:30.` (Gemini's `en-US` short time with a zone name).
fn parse_clock(text: &str) -> Option<ResetClock> {
    let mut parts = text.split_whitespace();
    let (h, m) = parts.next()?.split_once(':')?;
    let hour: u32 = h.parse().ok()?;
    let minute: u32 = m.parse().ok()?;
    let meridiem = parts.next()?.trim_end_matches('.');
    if !(1..=12).contains(&hour) || minute > 59 {
        return None;
    }
    let hour = match meridiem {
        "AM" => hour % 12,
        "PM" => hour % 12 + 12,
        _ => return None,
    };
    Some(ResetClock { hour, minute })
}

/// When the daily quota resets, in Unix ms.
///
/// With a clock read from the dialog (Gemini formats it in the machine's local time), the
/// next occurrence of that clock after `now_ms`. Without one, the next midnight in
/// US Pacific time, when Gemini API per-day quotas reset.
#[must_use]
pub fn reset_at_ms(now_ms: i64, local_offset_min: i32, resets: Option<ResetClock>) -> i64 {
    if let Some(clock) = resets {
        next_clock(
            now_ms,
            i64::from(local_offset_min) * MINUTE_MS,
            i64::from(clock.hour * 60 + clock.minute) * MINUTE_MS,
        )
    } else {
        let guess = next_clock(now_ms, pacific_offset_ms(now_ms), 0);
        // If the offset changes before that midnight, recompute with the new one.
        next_clock(now_ms, pacific_offset_ms(guess), 0)
    }
}

fn next_clock(now_ms: i64, offset_ms: i64, clock_ms: i64) -> i64 {
    let local = now_ms + offset_ms;
    let mut at = local.div_euclid(DAY_MS) * DAY_MS + clock_ms;
    if at <= local {
        at += DAY_MS;
    }
    at - offset_ms
}

/// US Pacific offset: PDT (UTC-7) from the second Sunday of March 10:00 UTC to the first
/// Sunday of November 09:00 UTC, otherwise PST (UTC-8).
fn pacific_offset_ms(at_ms: i64) -> i64 {
    let year = civil_from_days(at_ms.div_euclid(DAY_MS)).0;
    let start = (nth_sunday(year, 3, 2) * DAY_MS) + 10 * 3_600_000;
    let end = (nth_sunday(year, 11, 1) * DAY_MS) + 9 * 3_600_000;
    let hours = if (start..end).contains(&at_ms) {
        -7
    } else {
        -8
    };
    hours * 3_600_000
}

/// Days since 1970-01-01 of the `n`th Sunday of `month`.
fn nth_sunday(year: i64, month: u32, n: i64) -> i64 {
    let first = days_from_civil(year, month, 1);
    // 1970-01-01 was a Thursday (weekday 4, Sunday = 0).
    let weekday = (first + 4).rem_euclid(7);
    first + (7 - weekday) % 7 + 7 * (n - 1)
}

// Howard Hinnant's civil-date algorithms.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = u32::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
    let month = u32::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// The local UTC offset in minutes, from `now_ms` and the local wall clock at that instant
/// (`[year, month, day, hour, minute, second]`, as `sb_pty::winenv::local_clock` returns it).
#[must_use]
pub fn local_offset_min(now_ms: i64, clock: [u16; 6]) -> i32 {
    let [year, month, day, hour, minute, second] = clock.map(i64::from);
    let days = days_from_civil(
        year,
        u32::try_from(month).unwrap_or(1),
        u32::try_from(day).unwrap_or(1),
    );
    let local_ms = ((days * 24 + hour) * 60 + minute) * MINUTE_MS + second * 1000;
    let diff = local_ms - now_ms.div_euclid(1000) * 1000;
    // Round to the nearest minute.
    i32::try_from((diff + MINUTE_MS / 2).div_euclid(MINUTE_MS)).unwrap_or(0)
}
