use super::State;

// Return the live footer and the row immediately above the prompt's chrome.
fn prompt_context(screen: &str) -> Option<(&str, &str)> {
    let mut rows = screen.lines().rev().map(str::trim_end).peekable();
    while rows.peek() == Some(&"") {
        rows.next();
    }

    // Only the footer below the live prompt counts; the transcript can quote these same hints.
    let footer = rows.next()?;
    let bottom = rows.next()?;
    if bottom.chars().count() < 8 || !bottom.chars().all(|c| c == '─') {
        return None;
    }
    loop {
        match rows.next() {
            Some(row)
                if row.strip_prefix('❯').is_some_and(|input| {
                    input.is_empty() || input.starts_with(char::is_whitespace)
                }) =>
            {
                break;
            }
            Some(row) if row.is_empty() || row.starts_with("  ") => {}
            _ => return None,
        }
    }
    if rows.next()? != bottom {
        return None;
    }
    let mut above = rows.next().unwrap_or_default();
    if above.ends_with("· /effort") {
        above = rows.next().unwrap_or_default();
    }
    Some((footer, above))
}

pub(super) fn classify(screen: &str) -> State {
    let Some((footer, above)) = prompt_context(screen) else {
        return State::Unknown;
    };
    let mut idle = false;
    let mut working = false;
    for hint in footer.split('·').map(str::trim) {
        match hint {
            "esc to interrupt" | "Esc to interrupt" => working = true,
            "? for shortcuts" => idle = true,
            hint if hint.starts_with("esc ") || hint.starts_with("Esc ") => return State::Unknown,
            hint if permission_mode(hint) => idle = true,
            _ => {}
        }
    }
    if working {
        return State::Working;
    }

    // A clipped footer can omit the interrupt hint. Do not call a visible spinner idle.
    if idle && !spinner_line(above) {
        State::Idle
    } else {
        State::Unknown
    }
}

fn permission_mode(hint: &str) -> bool {
    let Some(mode) = hint.strip_prefix("⏵⏵ ").or_else(|| hint.strip_prefix("⏸ ")) else {
        return false;
    };
    let mode = mode.strip_suffix(" (shift+tab to cycle)").unwrap_or(mode);
    matches!(
        mode,
        "auto mode on"
            | "manual mode on"
            | "plan mode on"
            | "accept edits on"
            | "bypass permissions on"
            | "don't ask mode on"
    )
}

fn spinner_line(row: &str) -> bool {
    row.trim_start()
        .split_once(' ')
        .is_some_and(|(spinner, text)| {
            matches!(spinner, "·" | "✢" | "✳" | "✶" | "✻" | "✽")
                && (text.contains('…') || text.contains("..."))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BORDER: &str =
        "───────────────────────────────────────────────────────────────────────────";
    const EFFORT: &str =
        "                                                       ◐ medium · /effort";

    fn screen(above: &str, input: &str, footer: &str) -> String {
        format!("{above}\n{EFFORT}\n{BORDER}\n❯\u{a0}{input}\n{BORDER}\n  {footer}\n\n")
    }

    #[test]
    fn interrupt_hint_below_prompt_means_working() {
        let capture = screen(
            "✽ Metamorphosing…",
            "",
            "⏵⏵ auto mode on (shift+tab to cycle) · esc to interrupt · ← for agents",
        );
        assert_eq!(classify(&capture), State::Working);
        assert_eq!(
            classify(&screen("", "", "esc to interrupt")),
            State::Working
        );
    }

    #[test]
    fn stock_idle_footers_ignore_transcript_and_draft_text() {
        for footer in [
            "? for shortcuts",
            "⏸ manual mode on · ? for shortcuts · ← for agents",
            "⏸ plan mode on (shift+tab to cycle) · ← for agents",
            "⏵⏵ auto mode on (shift+tab to cycle) · ← for agents",
        ] {
            let capture = screen(
                "old escape hint: esc to interrupt\n✻ Cooked for 42s\n",
                "draft\n  esc to interrupt",
                footer,
            );
            assert_eq!(classify(&capture), State::Idle);
        }
    }

    #[test]
    fn clipped_footer_with_spinner_is_unknown() {
        assert_eq!(
            classify(&screen("✽ Metamorphosing…", "", "⏵⏵ auto mode on")),
            State::Unknown
        );
        assert_eq!(classify(&screen("", "", "← for agents")), State::Unknown);
    }

    #[test]
    fn dialogs_and_unanchored_hints_are_unknown() {
        for capture in [
            "Let's get started.\n ❯ Dark mode",
            "Do you want to proceed?\n ❯ 1. Yes\n   2. No\n Esc to cancel",
            "old transcript\nesc to interrupt",
            &screen("", "", "? for shortcuts · Esc to cancel"),
        ] {
            assert_eq!(classify(capture), State::Unknown);
        }
    }
}
