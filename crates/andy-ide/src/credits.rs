//! What an agent says is left on its account, turned into the one figure the status line shows.
//!
//! The agent sends its provider's own words — the very lines `/usage` prints — and this picks the
//! balance out of them. The choice is a preference and not a parse of unknown text: a top-up first,
//! then anything that names what is left, and otherwise the first line carrying a figure at all.
//! Nothing is thrown away: the whole block is shown on hover, so a provider whose form nobody has
//! written code for yet is still read correctly by the person looking at it.

/// The labels the panel prefers, most wanted first.
const WANTED: [&str; 6] = [
    "top-up",
    "top up",
    "balance",
    "remaining",
    "usable",
    "credits",
];

/// The balance in a provider's lines: its label, and what it says. `None` when no line carries a
/// figure — a provider with nothing to report says nothing, and nothing is not zero.
pub fn balance(lines: &[String]) -> Option<(String, String)> {
    let split = |line: &str| -> Option<(String, String)> {
        let (label, amount) = line.split_once(':')?;
        let (label, amount) = (label.trim(), amount.trim());
        // A window of a limit is not money: `Weekly: 99% remaining (1% used)` is what is left of a
        // plan, and the row shows it as a limit rather than as a balance. A count or an address is
        // not money either.
        (!label.is_empty()
            && amount.chars().any(|c| c.is_ascii_digit())
            && percent_left(amount).is_none()
            && parse_limit_line(line).is_none()
            && !amount.contains("://")
            && !amount.contains('/'))
        .then(|| (label.to_owned(), amount.to_owned()))
    };
    for wanted in WANTED {
        let found = lines.iter().find_map(|line| {
            split(line).filter(|(label, _)| label.to_lowercase().contains(wanted))
        });
        if found.is_some() {
            return found;
        }
    }
    lines.iter().find_map(|line| split(line))
}

/// A limit a provider reports: the window it belongs to, and how much of it is still there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limit {
    /// The window in the provider own words: `Rolling window`, `Weekly`, `Monthly`, `Today`...
    pub label: String,
    /// What is left of it, in percent.
    pub left: u8,
}

impl Limit {
    /// Whether this is a short window — a rolling/daily/session allowance, the one that answers
    /// whether work can go on right now. It takes the unlabelled front place in the row.
    fn is_short(&self) -> bool {
        let label = self.label.to_ascii_lowercase();
        ["rolling", "today", "daily", "day", "session", "hour"]
            .iter()
            .any(|word| label.contains(word))
    }

    /// The window in one letter: a week is `W`, a month is `M`, a short window `D`; anything else
    /// keeps the first letter of its own name (`API key quota` is `A`).
    pub fn initial(&self) -> char {
        let label = self.label.to_ascii_lowercase();
        if label.contains("week") {
            'W'
        } else if label.contains("month") {
            'M'
        } else if self.is_short() {
            'D'
        } else {
            self.label
                .chars()
                .next()
                .map(|letter| letter.to_ascii_uppercase())
                .unwrap_or('?')
        }
    }
}

/// The limits in a block of account lines, however the provider writes each one.
///
/// Both shapes Hermes renders are read: the labelled form
/// (`Weekly: 99% remaining (1% used) • resets in 5d 7h`) and the usage-window row
/// (`Today  [|||||     ]  24% used  ·  resets in 5h`). A share may be a percentage or a pair of
/// counts (`300/1000 used`, `300 of 1000 remaining`, `$70.00 of $100.00 remaining`); every one is
/// turned into the percentage left. Money (`Top-up credits: $14.06`) and non-window lines stay
/// out, because they are not limits.
pub fn limits(lines: &[String]) -> Vec<Limit> {
    lines
        .iter()
        .filter_map(|line| parse_limit_line(line))
        .collect()
}

/// The windows as the row shows them: `Limits: 96% (w:99% m:98%)`.
///
/// The figure in front is the rolling/daily window, without a letter: it answers "can I work now",
/// and it is the one a person wants without reading brackets — so it keeps the front place even
/// when a longer window is tighter, and the week and the month follow in the provider order, each
/// with its letter. A subscription that reports no rolling window is led by the window that runs
/// out first, because then the tightest is what the front place can say at all. One window alone
/// needs no parentheses.
pub fn limits_figure(limits: &[Limit]) -> Option<String> {
    let front = limits.iter().position(Limit::is_short).or_else(|| {
        limits
            .iter()
            .enumerate()
            .min_by_key(|(_, limit)| limit.left)
            .map(|(index, _)| index)
    })?;
    let mut others: Vec<String> = Vec::new();
    for (index, limit) in limits.iter().enumerate() {
        if index != front {
            others.push(format!(
                "{}:{}%",
                limit.initial().to_ascii_lowercase(),
                limit.left
            ));
        }
    }
    let mut figure = format!("Limits: {}%", limits[front].left);
    if !others.is_empty() {
        figure.push_str(&format!(" ({})", others.join(" ")));
    }
    Some(figure)
}

/// The one figure the status line shows: the limits first, and the account's credits beside them
/// in brackets when the provider reports both. A provider that reports only one of the two looks
/// exactly as it did before — `$14.06`, or `Limits: 70%`.
pub fn account_figure(limits: &[Limit], balance: Option<&str>) -> Option<String> {
    let limits = limits_figure(limits);
    let balance = balance.map(str::trim).filter(|amount| !amount.is_empty());
    match (limits, balance) {
        (Some(limits), Some(balance)) => Some(format!("{limits} ({balance})")),
        (Some(limits), None) => Some(limits),
        (None, Some(balance)) => Some(balance.to_owned()),
        (None, None) => None,
    }
}

/// One line of a provider's block as a limit, or `None` when it is not a share of a window.
fn parse_limit_line(line: &str) -> Option<Limit> {
    let cleaned = line.replace("**", "");
    let line = cleaned.trim();
    if line.is_empty() {
        return None;
    }
    if let Some((raw_label, value)) = line.split_once(':') {
        let label = clean_label(raw_label);
        if label.is_empty() || label.eq_ignore_ascii_case("provider") {
            return None;
        }
        if let Some((left, _)) = percent_share(value, Some(&label)) {
            return Some(Limit { label, left });
        }
        if allows_ratio(&label)
            && let Some((left, _)) = ratio_share(value, Some(&label))
        {
            return Some(Limit { label, left });
        }
        return None;
    }
    // The usage-window layout has no colon: `Today  [|||       ]  24% used  ·  resets in 5h`.
    let ratio = percent_share(line, None)
        .map(|(left, start)| (left, start, false))
        .or_else(|| ratio_share(line, None).map(|(left, start)| (left, start, true)));
    let (left, start, is_ratio) = ratio?;
    let label = clean_label(&line[..start]);
    if label.is_empty() {
        return None;
    }
    if is_ratio {
        if !allows_ratio(&label) {
            return None;
        }
    } else if !windowish(&label) {
        return None;
    }
    Some(Limit { label, left })
}

/// A label without its surrounding markdown, bullets or progress-bar tail.
fn clean_label(raw: &str) -> String {
    let trimmed = raw.trim();
    let start = trimmed
        .char_indices()
        .find(|(_, c)| c.is_alphanumeric())
        .map(|(index, _)| index)
        .unwrap_or(0);
    let label = trimmed[start..].trim_end_matches(|c: char| !(c.is_alphanumeric() || c == ')'));
    label.trim().to_owned()
}

/// Whether a label names a day/week/month (or short rolling) window.
fn windowish(label: &str) -> bool {
    let label = label.to_lowercase();
    [
        "day", "today", "daily", "week", "weekly", "month", "monthly", "rolling", "session",
        "hour", "5-hour", "5h",
    ]
    .iter()
    .any(|word| label.contains(word))
}

/// Whether a count pair on this line belongs to a limit rather than to an extra-usage detail.
fn allows_ratio(label: &str) -> bool {
    let label = label.to_lowercase();
    windowish(&label) || label.contains("limit") || label.contains("quota")
}

/// How much of a window is left, read from the words of the provider: `99% remaining`, `42% left`,
/// `57% used` turned around, or `used: 57%` / `Daily used: 57%`. `None` when the line says nothing
/// about a share of a window.
fn percent_left(value: &str) -> Option<u8> {
    percent_share(value, None).map(|(left, _)| left)
}

/// The percentage left and the byte offset of the percentage's number.
fn percent_share(text: &str, label: Option<&str>) -> Option<(u8, usize)> {
    let mut from = 0;
    while let Some(relative) = text[from..].find('%') {
        let at = from + relative;
        let head = &text[..at];
        if let Some((percent, number_start)) = number_before_end(head) {
            let tail = &text[at + 1..];
            let after = tail.trim_start().to_lowercase();
            let before = head[..number_start].to_lowercase();
            let label_lower = label.map(str::to_lowercase).unwrap_or_default();
            let direction = direction_words(&after)
                .or_else(|| direction_words(&before))
                .or_else(|| {
                    (label.is_some_and(windowish))
                        .then(|| direction_words(&label_lower))
                        .flatten()
                });
            if let Some(remaining) = direction {
                let percent = percent.clamp(0.0, 100.0);
                let left = if remaining { percent } else { 100.0 - percent };
                return Some((left.round().clamp(0.0, 100.0) as u8, number_start));
            }
        }
        from = at + 1;
    }
    None
}

/// Reads a share written as a pair (`300/1000 used`, `300 of 1000 remaining`,
/// `$70.00 of $100.00 remaining`) into the percentage left and its number offset.
fn ratio_share(text: &str, label: Option<&str>) -> Option<(u8, usize)> {
    let lower = text.to_lowercase();
    let mut separators: Vec<(usize, usize)> = Vec::new();
    let mut from = 0;
    while let Some(relative) = text[from..].find('/') {
        let at = from + relative;
        let before_slash = text[..at].chars().next_back();
        let after_slash = text[at + 1..].chars().next();
        if before_slash != Some(':') && after_slash != Some('/') {
            separators.push((at, at + 1));
        }
        from = at + 1;
    }
    for needle in [" out of ", " of "] {
        let mut from = 0;
        while let Some(relative) = lower[from..].find(needle) {
            let at = from + relative;
            separators.push((at, at + needle.len()));
            from = at + needle.len();
        }
    }
    separators.sort_by_key(|(start, _)| *start);
    for (separator, after_separator) in separators {
        let Some((left_value, number_start)) = number_before_end(&text[..separator]) else {
            continue;
        };
        let right_slice = &text[after_separator..];
        let Some((right_value, right_end)) = number_from_start(right_slice) else {
            continue;
        };
        if right_value <= 0.0 || left_value < 0.0 {
            continue;
        }
        // A date or a path is not a fraction: `2026/12/02` continues into another number.
        let rest_after_number = &right_slice[right_end..];
        if rest_after_number.starts_with('/')
            || (rest_after_number.starts_with('-')
                && rest_after_number[1..].starts_with(|c: char| c.is_ascii_digit()))
        {
            continue;
        }
        let after = rest_after_number.to_lowercase();
        let before = text[..number_start].to_lowercase();
        let label_lower = label.map(str::to_lowercase).unwrap_or_default();
        let remaining = direction_words(&after)
            .or_else(|| direction_words(&before))
            .or_else(|| direction_words(&label_lower))
            .unwrap_or(false);
        let fraction = (left_value / right_value).clamp(0.0, 1.0) * 100.0;
        let left = if remaining {
            fraction
        } else {
            100.0 - fraction
        };
        return Some((left.round().clamp(0.0, 100.0) as u8, number_start));
    }
    None
}

/// The direction a phrase names: `true` for what is left, `false` for what was used.
fn direction_words(text: &str) -> Option<bool> {
    if text.contains("remaining") || text.contains("left") || text.contains("available") {
        Some(true)
    } else if text.contains("used") || text.contains("spent") || text.contains("consumed") {
        Some(false)
    } else {
        None
    }
}

/// The number at the end of `text`, with the byte offset where it begins.
fn number_before_end(text: &str) -> Option<(f64, usize)> {
    let trimmed = text.trim_end();
    let bytes = trimmed.as_bytes();
    let mut start = bytes.len();
    while start > 0 {
        let byte = bytes[start - 1];
        if byte.is_ascii_digit() || byte == b'.' || byte == b',' {
            start -= 1;
        } else {
            break;
        }
    }
    if start == bytes.len() {
        return None;
    }
    let token = trimmed[start..].replace(',', "");
    token.parse::<f64>().ok().map(|value| (value, start))
}

/// The number at the start of `text` (skipping whitespace and a currency sign), with the byte
/// offset just past it.
fn number_from_start(text: &str) -> Option<(f64, usize)> {
    let start = text
        .char_indices()
        .find(|(_, c)| !c.is_whitespace() && !matches!(c, '$' | '€' | '£' | '¥'))
        .map(|(index, _)| index)?;
    let rest = &text[start..];
    let end = rest
        .char_indices()
        .find(|(_, c)| !(c.is_ascii_digit() || *c == '.' || *c == ','))
        .map(|(index, _)| index)
        .unwrap_or(rest.len());
    if end == 0 {
        return None;
    }
    let token = rest[..end].replace(',', "");
    token.parse::<f64>().ok().map(|value| (value, start + end))
}

/// The provider a model id belongs to: `nous:anthropic/claude` and `opencode-go:deepseek` both carry
/// it before the first separator, and an id with no separator names nobody in particular.
pub fn provider_of(model: &str) -> Option<&str> {
    let key = model.split([':', '/']).next().unwrap_or_default().trim();
    (key.len() < model.len()).then_some(key)
}

/// The provider a block of the account's lines names in itself — `Provider: nous` — if it names one.
///
/// The label is the block's own and not a guess at prose: a provider that says nothing about itself
/// leaves this empty, and then the agent's own word for the block is all there is to go on.
pub fn named_provider(lines: &[String]) -> Option<&str> {
    lines.iter().find_map(|line| {
        let (label, value) = line.split_once(':')?;
        (label.trim().eq_ignore_ascii_case("provider") && !value.trim().is_empty())
            .then(|| value.trim())
    })
}

/// Whether a block of account lines is the account of `provider`.
///
/// A block that names a provider of its own is that provider's, whatever the agent called it beside
/// the lines; a block that names none is the one the agent said it was. Nothing said at all is taken
/// as this provider's: an agent that keeps no such record still shows what it sent.
pub fn belongs(lines: &[String], said: Option<&str>, provider: &str) -> bool {
    if let Some(named) = named_provider(lines) {
        return same_provider(named, provider);
    }
    said.map(|said| same_provider(said, provider))
        .unwrap_or(true)
}

/// Whether two names are the same provider: the key in front of the model id and the key the account
/// block prints are the same word, and a display name in front of it (`Nous Portal`) still starts with
/// it. Case is not part of a name.
fn same_provider(one: &str, other: &str) -> bool {
    fn key(name: &str) -> String {
        name.split_whitespace()
            .next()
            .unwrap_or_default()
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
            .to_lowercase()
    }
    let (one, other) = (key(one), key(other));
    !one.is_empty()
        && !other.is_empty()
        && (one == other || one.starts_with(&other) || other.starts_with(&one))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(of: &[&str]) -> Vec<String> {
        of.iter().map(|line| (*line).to_owned()).collect()
    }

    #[test]
    fn the_top_up_balance_is_the_figure_that_line_shows() {
        // The lines Nous sends for Andy's account, as they arrive over ACP.
        let nous = lines(&[
            "📈 Nous credits",
            "Provider: nous",
            "Subscription credits: $0.00",
            "Top-up credits: $14.06",
            "Total usable: $14.06",
        ]);
        assert_eq!(
            balance(&nous),
            Some(("Top-up credits".to_owned(), "$14.06".to_owned()))
        );
    }

    #[test]
    fn a_provider_that_says_it_another_way_is_still_read() {
        // The point of taking lines rather than fields: a provider nobody has written code for yet
        // puts its balance in its own words, and the panel shows what it said.
        assert_eq!(
            balance(&lines(&[
                "Plan: plus",
                "Balance: 12.5 EUR",
                "Spent this month: 3.10 EUR"
            ])),
            Some(("Balance".to_owned(), "12.5 EUR".to_owned()))
        );
        assert_eq!(
            balance(&lines(&["Weekly window", "Left: 42%"])),
            Some(("Left".to_owned(), "42%".to_owned()))
        );
    }

    #[test]
    fn what_is_left_beats_a_named_purse_that_is_empty() {
        // Without a top-up line, "Total usable" is the account's figure; a subscription purse that
        // happens to be empty is not it.
        assert_eq!(
            balance(&lines(&[
                "Subscription credits: $0.00",
                "Total usable: $14.06"
            ])),
            Some(("Total usable".to_owned(), "$14.06".to_owned()))
        );
    }

    #[test]
    fn nothing_to_report_is_not_a_balance_of_zero() {
        assert_eq!(balance(&[]), None);
        assert_eq!(balance(&lines(&["Provider: nous", "Nous credits"])), None);
    }

    #[test]
    fn a_window_of_a_limit_is_a_limit_and_not_a_balance() {
        // What OpenCode Go answers on /zen/go/v1/usage, as the agent renders it for the status line.
        let go = lines(&[
            "\u{1f4c8} Account limits",
            "Provider: opencode-go",
            "Rolling window: 99% remaining (1% used) • resets in 3h 10m (2026-11-03 19:40 UTC)",
            "Weekly: 99% remaining (1% used) • resets in 5d 7h (2026-11-09 00:00 UTC)",
            "Monthly: 100% remaining (0% used) • resets in 28d 20h (2026-12-02 12:31 UTC)",
        ]);
        assert_eq!(balance(&go), None, "a window was read as money");
        assert_eq!(
            limits(&go),
            vec![
                Limit {
                    label: "Rolling window".to_owned(),
                    left: 99
                },
                Limit {
                    label: "Weekly".to_owned(),
                    left: 99
                },
                Limit {
                    label: "Monthly".to_owned(),
                    left: 100
                },
            ]
        );
        assert_eq!(
            limits_figure(&limits(&go)),
            Some("Limits: 99% (w:99% m:100%)".to_owned())
        );
    }

    #[test]
    fn a_window_that_says_what_was_spent_is_turned_around() {
        assert_eq!(percent_left("57% used"), Some(43));
        assert_eq!(percent_left("57% spent of 100"), Some(43));
        assert_eq!(percent_left("43% left"), Some(43));
        assert_eq!(percent_left("unavailable"), None);
        // Money is not a share of a window.
        assert_eq!(percent_left("$14.06"), None);
    }

    #[test]
    fn every_window_is_in_the_row_in_the_order_the_provider_sent_them() {
        let block = lines(&[
            "Weekly: 40% remaining",
            "Monthly: 5% remaining",
            "Rolling window: 80% remaining",
        ]);
        // The rolling window in front, unlabelled - it is the one that answers what is left today -
        // and the others in the provider order with their letters, the tightest among them included:
        // a week that runs out first is still written down, in the brackets.
        assert_eq!(
            limits_figure(&limits(&block)),
            Some("Limits: 80% (w:40% m:5%)".to_owned())
        );
        // A subscription with no rolling window is led by the one that runs out first.
        assert_eq!(
            limits_figure(&limits(&lines(&[
                "Weekly: 40% remaining",
                "Monthly: 5% remaining",
            ]))),
            Some("Limits: 5% (w:40%)".to_owned())
        );
        // A window on its own needs no parentheses.
        assert_eq!(
            limits_figure(&limits(&lines(&["Monthly: 40% remaining"]))),
            Some("Limits: 40%".to_owned())
        );
        assert_eq!(limits_figure(&[]), None);
    }

    #[test]
    fn a_model_id_names_its_provider_before_the_first_separator() {
        assert_eq!(provider_of("nous:anthropic/claude-opus-5"), Some("nous"));
        assert_eq!(
            provider_of("opencode-go:deepseek-v4.1-flash"),
            Some("opencode-go")
        );
        assert_eq!(provider_of("nous/hermes-4"), Some("nous"));
        // An id that is only a name belongs to nobody in particular.
        assert_eq!(provider_of("hermes-4"), None);
    }

    #[test]
    fn a_block_of_lines_names_its_own_provider() {
        // What Hermes sends beside the money: the account says whose it is, in its own line.
        let nous = lines(&[
            "\u{1f4c8} Nous credits",
            "Provider: nous",
            "Top-up credits: $3.56",
        ]);
        assert_eq!(named_provider(&nous), Some("nous"));
        assert_eq!(named_provider(&lines(&["Top-up credits: $3.56"])), None);
    }

    #[test]
    fn a_block_that_names_another_provider_is_not_this_models_account() {
        let nous = lines(&["Provider: nous", "Top-up credits: $3.56"]);
        // The agent named the block after the model in front, and the block itself says otherwise:
        // the lines win, because they are the provider's own words about itself.
        assert!(!belongs(&nous, Some("opencode-go"), "opencode-go"));
        assert!(belongs(&nous, Some("opencode-go"), "nous"));
        // A block with nothing to say about itself is the one the agent said it was.
        let quiet = lines(&["Top-up credits: $3.56"]);
        assert!(belongs(&quiet, Some("opencode-go"), "opencode-go"));
        assert!(!belongs(&quiet, Some("nous"), "opencode-go"));
        // And an agent that says nothing either way still shows what it sent.
        assert!(belongs(&quiet, None, "opencode-go"));
    }

    #[test]
    fn usage_window_rows_are_read_without_colons() {
        // The stacked-bar layout Hermes sends for usage-window plans: no colon, a bar inside the
        // label, `% used` after the number, and the credits balance in a separate line.
        let block = lines(&[
            "Ultra",
            "Today  [|||||||   ]  24% used  ·  resets in 5h",
            "This week  [||||      ]  40% used  ·  resets in 5d",
            "Large models (monthly)  [|         ]  10% used  ·  resets in 20d",
            "Top-up credits: $7.75",
        ]);
        assert_eq!(
            limits(&block),
            vec![
                Limit {
                    label: "Today".to_owned(),
                    left: 76
                },
                Limit {
                    label: "This week".to_owned(),
                    left: 60
                },
                Limit {
                    label: "Large models (monthly)".to_owned(),
                    left: 90
                },
            ]
        );
        assert_eq!(
            limits_figure(&limits(&block)),
            Some("Limits: 76% (w:60% m:90%)".to_owned())
        );
        assert_eq!(
            account_figure(
                &limits(&block),
                balance(&block).map(|(_, amount)| amount).as_deref()
            ),
            Some("Limits: 76% (w:60% m:90%) ($7.75)".to_owned())
        );
    }

    #[test]
    fn the_real_nous_portal_lines_are_read_as_one_limits_figure() {
        // What the container's Nous portal account renders today (captured from the live block).
        let block = lines(&[
            "Hermes Plus",
            "Today       [|||||     ]  52% used  ·  resets in 19h",
            "This week   [|         ]  14% used  ·  resets in 6d 19h",
            "This month  [|         ]  13% used  ·  resets in 28d 13h",
            "Keep going on credits: off. Hermes waits for the reset (turn on in /billing topup).",
            "Top-up credits: $2.44",
            "Renews: Jan 13, 2027",
            "Top up via /billing topup",
        ]);
        assert_eq!(
            limits(&block),
            vec![
                Limit {
                    label: "Today".to_owned(),
                    left: 48
                },
                Limit {
                    label: "This week".to_owned(),
                    left: 86
                },
                Limit {
                    label: "This month".to_owned(),
                    left: 87
                },
            ]
        );
        assert_eq!(
            limits_figure(&limits(&block)),
            Some("Limits: 48% (w:86% m:87%)".to_owned())
        );
        assert_eq!(
            account_figure(
                &limits(&block),
                balance(&block).map(|(_, amount)| amount).as_deref()
            ),
            Some("Limits: 48% (w:86% m:87%) ($2.44)".to_owned())
        );
    }

    #[test]
    fn a_credits_balance_sits_beside_the_limits_in_brackets() {
        // Codex answers `Session`/`Weekly` plus a separate `Credits balance`; OpenRouter answers an
        // API key quota plus credits. Both keep the limits in front and the money in brackets.
        let codex = lines(&[
            "\u{1f4c8} Account limits",
            "Provider: openai-codex (Pro)",
            "Session: 10% remaining (90% used) • resets in 4h",
            "Weekly: 60% remaining (40% used) • resets in 2d",
            "Credits balance: $12.50",
        ]);
        assert_eq!(
            limits_figure(&limits(&codex)),
            Some("Limits: 10% (w:60%)".to_owned())
        );
        assert_eq!(
            account_figure(&limits(&codex), balance(&codex).map(|(_, a)| a).as_deref()),
            Some("Limits: 10% (w:60%) ($12.50)".to_owned())
        );

        let openrouter = lines(&[
            "\u{1f4c8} Account limits",
            "Provider: openrouter",
            "API key quota: 70% remaining (30% used) • $70.00 of $100.00 remaining • resets monthly",
            "Credits balance: $289.08",
            "API key usage: $12.50 total • $0.50 today • $2.00 this week • $8.00 this month",
        ]);
        assert_eq!(
            limits(&openrouter),
            vec![Limit {
                label: "API key quota".to_owned(),
                left: 70
            }]
        );
        assert_eq!(
            balance(&openrouter),
            Some(("Credits balance".to_owned(), "$289.08".to_owned()))
        );
        assert_eq!(
            account_figure(
                &limits(&openrouter),
                balance(&openrouter).map(|(_, a)| a).as_deref()
            ),
            Some("Limits: 70% ($289.08)".to_owned())
        );
    }

    #[test]
    fn counts_and_turnarounds_are_read_as_percent_left() {
        let block = lines(&[
            "Daily: 300/1000 requests",
            "Weekly limit: 250 of 500 used",
            "Monthly remaining: 40 / 100",
        ]);
        assert_eq!(
            limits(&block),
            vec![
                Limit {
                    label: "Daily".to_owned(),
                    left: 70
                },
                Limit {
                    label: "Weekly limit".to_owned(),
                    left: 50
                },
                Limit {
                    label: "Monthly remaining".to_owned(),
                    left: 40
                },
            ]
        );
        assert_eq!(percent_left("75% used"), Some(25));
        assert_eq!(percent_left("used: 30%"), Some(70));
        assert_eq!(percent_left("remaining: 60%"), Some(60));
        // `Left: 42%` without a window stays what the old balance reading expected.
        assert_eq!(
            balance(&lines(&["Weekly window", "Left: 42%"])),
            Some(("Left".to_owned(), "42%".to_owned()))
        );
        // Money and extra-usage details are not limits or balances.
        assert_eq!(limits(&lines(&["Extra usage: 3.00 / 10.00 USD"])), vec![]);
        assert_eq!(balance(&lines(&["Top up: https://portal.example/1"])), None);
    }

    #[test]
    fn a_display_name_in_front_of_the_key_is_the_same_provider() {
        assert!(belongs(&lines(&["Provider: Nous Portal"]), None, "nous"));
        assert!(belongs(&lines(&["Provider: nous"]), None, "Nous Portal"));
        assert!(belongs(&[], Some("OpenCode Go"), "opencode-go"));
        assert!(!belongs(&[], Some("nous"), "opencode-go"));
    }
}
