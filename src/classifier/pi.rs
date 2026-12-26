use super::State;

const SPINNER: &str = "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏";

pub(super) fn classify(screen: &str) -> State {
    let mut rows = screen.lines().rev().map(str::trim_end).peekable();
    while rows.peek() == Some(&"") {
        rows.next();
    }

    // Anchor to the footer and editor, not mentions of status in the transcript.
    if !skip_pi_footer(&mut rows) {
        return State::Unknown;
    }
    let Some(bottom) = pi_editor_bottom(&mut rows) else {
        return State::Unknown;
    };
    // There must be at least one editable row between the borders.
    if rows.next().is_none_or(|row| row.starts_with("──")) {
        return State::Unknown;
    }
    let Some(top) = rows.by_ref().find(|row| row.starts_with("──")) else {
        return State::Unknown;
    };
    if let Some(label) = top.strip_prefix("── ")
        && let Some((label, rule)) = label.rsplit_once(' ')
        && rule.starts_with('─')
        && rule.chars().all(|c| c == '─')
        && working_label(label)
    {
        return State::Working;
    }
    let matching_width =
        top == bottom || (vim_border(bottom) && top.chars().count() == bottom.chars().count() + 1);
    if !plain_border(top) || !matching_width {
        return State::Unknown;
    }

    pi_standalone_state(&mut rows, vim_border(bottom))
}

fn pi_standalone_state<'a>(rows: &mut impl Iterator<Item = &'a str>, vim: bool) -> State {
    // In a replacement editor the stock loader renders before the above-editor widgets.
    let mut row = rows.next().unwrap_or_default();
    let separated = vim && row.is_empty();
    if separated {
        row = rows.next().unwrap_or_default();
        if row.starts_with("└─ ") {
            let heading = rows.find(|line| !line.starts_with("├─ "));
            if !heading.is_some_and(todo_heading) || rows.next() != Some("") {
                return State::Unknown;
            }
            row = rows.next().unwrap_or_default();
        }
    }

    let label = row.trim_start();
    if working_label(label) {
        // Unlike a transcript line, the stock loader has one column of padding and a blank above.
        if !separated || (row.strip_prefix(' ') == Some(label) && rows.next() == Some("")) {
            State::Working
        } else {
            State::Unknown
        }
    } else if label.starts_with(|c| SPINNER.contains(c)) {
        State::Unknown
    } else {
        State::Idle
    }
}

fn todo_heading(row: &str) -> bool {
    let heading = row
        .strip_prefix("● Todos (")
        .or_else(|| row.strip_prefix("○ Todos ("));
    heading
        .and_then(|counts| counts.strip_suffix(')')?.split_once('/'))
        .is_some_and(|(done, total)| done.parse::<u32>().is_ok() && total.parse::<u32>().is_ok())
}

fn skip_pi_footer<'a>(rows: &mut impl Iterator<Item = &'a str>) -> bool {
    let is_cwd = |row: &str| row.starts_with('/') || row.starts_with('~');
    let (Some(last), Some(previous)) = (rows.next(), rows.next()) else {
        return false;
    };
    // Pi renders at most one extension status row below the context-usage row.
    (has_context_usage(last) && is_cwd(previous))
        || (has_context_usage(previous) && rows.next().is_some_and(is_cwd))
}

fn pi_editor_bottom<'a>(rows: &mut impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let row = rows.next()?;
    let is_bottom = |row: &str| plain_border(row) || vim_border(row);
    if is_bottom(row) {
        return Some(row);
    }
    // A pi-lens widget can appear between the bottom border and the footer.
    let has_widget = std::iter::once(row)
        .chain(rows.by_ref())
        .take(20)
        .take_while(|row| !row.is_empty())
        .any(|row| row.split_whitespace().next() == Some("pi-lens"));
    if has_widget {
        rows.next().filter(|row| is_bottom(row))
    } else {
        None
    }
}

fn vim_border(row: &str) -> bool {
    let Some((rule, label)) = row.split_once(' ') else {
        return false;
    };
    plain_border(rule)
        && matches!(
            label.split_whitespace().next(),
            Some("INSERT" | "NORMAL" | "VISUAL" | "V-LINE" | "EX")
        )
}

fn plain_border(row: &str) -> bool {
    row.chars().count() >= 8 && row.chars().all(|c| c == '─')
}

fn has_context_usage(row: &str) -> bool {
    row.split_whitespace().any(|token| {
        let Some((usage, limit)) = token.split_once('/') else {
            return false;
        };
        let limit = limit.trim_end_matches(['k', 'm', 'K', 'M']);
        (usage == "?" || usage.strip_suffix('%').is_some_and(decimal)) && decimal(limit)
    })
}

fn decimal(number: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    number
        .split_once('.')
        .map_or_else(|| digits(number), |(a, b)| digits(a) && digits(b))
}

fn working_label(label: &str) -> bool {
    let Some((spinner, text)) = label.split_once(' ') else {
        return false;
    };
    if spinner.chars().count() != 1 || !SPINNER.contains(spinner) {
        return false;
    }
    let (message, hint) = text
        .split_once(" (")
        .map_or((text, ""), |(message, hint)| (message, hint));
    if matches!(message.trim_end_matches(['.', '…']), "Working")
        && (hint.is_empty() || hint.ends_with(" to interrupt)"))
    {
        return true;
    }
    // Some busy states use a cancellable status indicator instead of "Working".
    text.ends_with(" to cancel)")
        && [
            "Retrying (",
            "Compacting context... (",
            "Auto-compacting... (",
            "Context overflow detected, Auto-compacting... (",
            "Summarizing branch... (",
        ]
        .iter()
        .any(|prefix| text.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BORDER: &str = "────────────────────────────────────────────────────────────";

    fn screen(transcript: &str, top: &str, input: &str) -> String {
        format!(
            "{transcript}\n{top}\n{input}\n{BORDER}\n~/project (main)\n↑42 7.0%/200k (auto)   test-model\n\n"
        )
    }

    fn decorated_pi(above: &str) -> String {
        let lower: String = BORDER.chars().take(BORDER.chars().count() - 8).collect();
        format!(
            "{above}\n{BORDER}\n\n{lower} INSERT\n pi-lens  ✓ clean\n   · src/main.rs\n └─ click to collapse\n~/project (main)\n↑42 7.0%/200k (auto)   test-model\nLSP ready · usage 20%\n"
        )
    }

    #[test]
    fn idle_with_vim_border_and_widgets_and_footer_status() {
        let capture = decorated_pi("✦ Earlier output\n\n○ Todos (1/1)\n└─ ✓ Finished a task\n");
        assert_eq!(classify(&capture), State::Idle);
    }

    #[test]
    fn standalone_working_indicator_above_todo_widget() {
        let capture = decorated_pi(
            "Earlier output\n\n ⠋ Working\n\n● Todos (0/2)\n├─ ◐ Current task\n└─ ○ Next task\n",
        );
        assert_eq!(classify(&capture), State::Working);
    }

    #[test]
    fn embedded_working_indicator() {
        for label in [
            "⠋ Working",
            "⠹ Working... (escape to interrupt)",
            "⠏ Compacting context... (esc to cancel)",
        ] {
            let top = format!("── {label} ─────────────");
            assert_eq!(classify(&screen("", &top, "")), State::Working);
        }
    }

    #[test]
    fn legacy_standalone_working_indicator() {
        assert_eq!(
            classify(&screen("\n ⠴ Working… (esc to interrupt)", BORDER, "")),
            State::Working
        );
    }

    #[test]
    fn idle_with_empty_or_multiline_input_and_old_transcript() {
        let history = "⠋ Working\n\nOutput just arrived.\n";
        for input in ["", "draft\n   ⠋ Working"] {
            assert_eq!(classify(&screen(history, BORDER, input)), State::Idle);
        }
    }

    #[test]
    fn spinner_without_known_label_is_unknown() {
        for top in [
            "── ⠋ Working (esc to inter ───",
            "───⠋──────────────────",
            "── ⠋ Custom status ──────",
        ] {
            assert_eq!(classify(&screen("", top, "")), State::Unknown);
        }
    }

    #[test]
    fn missing_or_obscured_editor_or_footer_is_unknown() {
        for capture in [
            "",
            "⠋ Working\nThinking...",
            "Select a model:\n> test-model",
            &format!("{}\nChoose a session:", screen("", BORDER, "")),
        ] {
            assert_eq!(classify(capture), State::Unknown);
        }
    }
}
