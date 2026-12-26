use super::State;

pub(super) fn codex(screen: &str) -> State {
    let rows: Vec<_> = screen.trim_end().lines().map(str::trim).collect();
    let Some((above, footer)) = composer(&rows, '›') else {
        return State::Unknown;
    };
    if above.iter().rev().take(3).any(|line| codex_activity(line))
        || footer.iter().any(|line| codex_activity(line))
    {
        State::Working
    } else if footer.iter().any(|line| line.contains("? for shortcuts")) {
        State::Idle
    } else {
        State::Unknown
    }
}

pub(super) fn antigravity(screen: &str) -> State {
    let rows: Vec<_> = screen.trim_end().lines().map(str::trim).collect();
    let Some((_, footer)) = composer(&rows, '>') else {
        return State::Unknown;
    };
    if footer.iter().any(|line| line.contains("esc to cancel")) {
        State::Working
    } else if footer.iter().any(|line| line.contains("? for shortcuts")) {
        State::Idle
    } else {
        State::Unknown
    }
}

fn codex_activity(line: &str) -> bool {
    let line = line.strip_prefix("• ").unwrap_or(line);
    line.starts_with("Working (")
        || ["esc to interrupt)", "esc to stop)", "esc: stop)"]
            .iter()
            .any(|hint| line.contains(hint) && line.contains('('))
}

// Find the live composer, not a quoted prompt elsewhere in the transcript.
fn composer<'a>(rows: &'a [&str], prompt: char) -> Option<(&'a [&'a str], &'a [&'a str])> {
    let bottom = rows.iter().rposition(|row| rule(row))?;
    let top = rows[..bottom].iter().rposition(|row| rule(row))?;
    let input = rows.get(top + 1)?.strip_prefix(prompt)?;
    let footer = &rows[bottom + 1..];
    (top + 1 < bottom && (input.is_empty() || input.starts_with(' ')) && footer.len() <= 3)
        .then_some((&rows[..top], footer))
}

fn rule(line: &str) -> bool {
    let tail = line.trim_start_matches('─');
    let columns = (line.len() - tail.len()) / '─'.len_utf8();
    columns >= 8 && (tail.is_empty() || tail.trim_start().starts_with("ctx "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: &str = "────────────────────────────────────────";

    #[test]
    fn codex_finds_current_interrupt_hint_and_ignores_old_status() {
        let prompt = format!(
            "{RULE}\n› Ask Codex to do anything\n{RULE}\n  GPT-6.2 Sol high · /tmp/project\n  ← for agents · ? for shortcuts"
        );
        assert_eq!(
            codex(&format!(
                "• Investigating (2s • esc to interrupt)\n\n{prompt}"
            )),
            State::Working
        );
        assert_eq!(
            codex(&format!(
                "• Working (2s • esc to interrupt)\n\n• Done\n\n{prompt}"
            )),
            State::Idle
        );
        assert_eq!(codex("• Working (2s • esc to interrupt)"), State::Unknown);
    }

    #[test]
    fn antigravity_uses_live_footer_not_transcript_or_dialog() {
        assert_eq!(
            antigravity(&format!(
                "⣻  Generating...\n{RULE}\n>\n{RULE}\n-- INSERT -- esc to cancel        auto · Gemini Neon · high"
            )),
            State::Working
        );
        assert_eq!(
            antigravity(&format!(
                "esc to cancel\n{RULE}\n> Auto mode: edits & safe commands auto-approved\n{RULE} ctx 3%\n? for shortcuts        auto · Gemini Neon · high"
            )),
            State::Idle
        );
        assert_eq!(
            antigravity(
                "Do you trust the contents of this project?\n> Yes, I trust this folder\n  ↑/↓ Navigate · enter Confirm"
            ),
            State::Unknown
        );
    }
}
