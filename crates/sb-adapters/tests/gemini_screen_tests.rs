//! Gemini CLI dialogs that only show on screen (VT-16 follow-up): folder trust, auth
//! choice and the daily usage-limit dialog of an API-key sign-in.

use sb_adapters::gemini::screen::{self, Dialog, ResetClock};

const DAY: i64 = 86_400_000;

// 2026-12-13T12:00:00Z
const NOON_UTC: i64 = 1_797_163_200_000;

#[test]
fn folder_trust_dialog_is_recognised_inside_its_box() {
    let rows = [
        " ╭──────────────────────────────────────────────╮",
        " │ Do you trust the files in this folder?       │",
        " │ ● 1. Trust folder (shop)                     │",
        " ╰──────────────────────────────────────────────╯",
    ];
    assert_eq!(screen::scan(&rows), Some(Dialog::FolderTrust));
}

#[test]
fn auth_choice_dialog_is_recognised() {
    let rows = [
        "│ How would you like to authenticate for this project? │",
        "│   ● 1. Sign in with Google                            │",
        "│     2. Use Gemini API Key                             │",
    ];
    assert_eq!(screen::scan(&rows), Some(Dialog::AuthChoice));
}

#[test]
fn usage_limit_dialog_reads_model_and_reset_time() {
    let rows = [
        "│ Usage limit reached for gemini-3-flash.            │",
        "│ Access resets at 5:30 AM GMT+5:30.                  │",
        "│ /stats model for usage details                      │",
    ];
    assert_eq!(
        screen::scan(&rows),
        Some(Dialog::UsageLimit {
            model: "gemini-3-flash".into(),
            resets: Some(ResetClock {
                hour: 5,
                minute: 30
            }),
        })
    );
    let pm = [
        "Usage limit reached for all Pro models.",
        "Access resets at 12:05 PM PST.",
    ];
    assert_eq!(
        screen::scan(&pm),
        Some(Dialog::UsageLimit {
            model: "all Pro models".into(),
            resets: Some(ResetClock {
                hour: 12,
                minute: 5
            }),
        })
    );
    let midnight = [
        "Usage limit reached for gemini-3-pro.",
        "Access resets at 12:00 AM UTC.",
    ];
    assert!(matches!(
        screen::scan(&midnight),
        Some(Dialog::UsageLimit {
            resets: Some(ResetClock { hour: 0, minute: 0 }),
            ..
        })
    ));
}

#[test]
fn usage_limit_without_a_reset_line_has_no_clock() {
    let rows = [
        "Usage limit reached for gemini-3-flash.",
        "/model to switch models.",
    ];
    assert_eq!(
        screen::scan(&rows),
        Some(Dialog::UsageLimit {
            model: "gemini-3-flash".into(),
            resets: None
        })
    );
}

#[test]
fn ordinary_output_and_quoted_text_are_not_dialogs() {
    assert_eq!(screen::scan(&["> explain the code", "✦ Working"]), None);
    // A model answer that merely mentions the phrase mid-line is not the dialog.
    assert_eq!(
        screen::scan(&["The CLI prints \"Usage limit reached for X\" when quota runs out."]),
        None
    );
    assert_eq!(screen::scan(&[]), None);
}

#[test]
fn reset_uses_the_shown_local_clock_on_the_next_occurrence() {
    // Local time is UTC+5:30, so local now is 17:30; 05:30 local is tomorrow 00:00 UTC.
    let at = screen::reset_at_ms(
        NOON_UTC,
        330,
        Some(ResetClock {
            hour: 5,
            minute: 30,
        }),
    );
    assert_eq!(at, NOON_UTC + 12 * 3_600_000);
    // 18:00 local is still today: 12:30 UTC.
    let at = screen::reset_at_ms(
        NOON_UTC,
        330,
        Some(ResetClock {
            hour: 18,
            minute: 0,
        }),
    );
    assert_eq!(at, NOON_UTC + 30 * 60_000);
    // A clock equal to now means the next day.
    let at = screen::reset_at_ms(
        NOON_UTC,
        0,
        Some(ResetClock {
            hour: 12,
            minute: 0,
        }),
    );
    assert_eq!(at, NOON_UTC + DAY);
}

#[test]
fn reset_without_a_clock_is_the_next_midnight_pacific() {
    // December: PST (UTC-8). Next midnight PST after 12:00Z is 08:00Z the next day.
    assert_eq!(
        screen::reset_at_ms(NOON_UTC, 330, None),
        NOON_UTC + 20 * 3_600_000
    );
    // 2026-07-01T12:00:00Z: PDT (UTC-7). Next midnight PDT is 07:00Z on 2 July.
    let july = 1_782_907_200_000;
    assert_eq!(screen::reset_at_ms(july, 0, None), july + 19 * 3_600_000);
    // 2026-03-08 is the second Sunday of March: PDT from 10:00Z. At 09:00Z it is still
    // PST (01:00 local), so the next midnight is 2026-03-09 00:00 PDT = 07:00Z.
    let dst_day = 1_772_960_400_000; // 2026-03-08T09:00:00Z
    assert_eq!(
        screen::reset_at_ms(dst_day, 0, None),
        dst_day + 22 * 3_600_000
    );
}

#[test]
fn local_offset_comes_from_the_local_wall_clock() {
    // 12:00Z shown as 17:30 local: +5:30.
    assert_eq!(
        screen::local_offset_min(NOON_UTC, [2026, 12, 13, 17, 30, 0]),
        330
    );
    // Shown as 04:00 local: -8:00.
    assert_eq!(
        screen::local_offset_min(NOON_UTC + 999, [2026, 12, 13, 4, 0, 0]),
        -480
    );
    // Across midnight: 12:00Z shown as 01:00 next day = +13:00.
    assert_eq!(
        screen::local_offset_min(NOON_UTC, [2026, 12, 14, 1, 0, 0]),
        780
    );
}
