use crate::roblox::clean_cookie;

const WARNING: &str = "_|WARNING";
// Discord hides what is between two of these
const SPOILER: &str = "||";

#[derive(Debug, PartialEq)]
pub enum Entry {
    Cookie {
        cookie: String,
        password: Option<String>,
    },
    Login {
        username: String,
        password: String,
    },
    Unknown,
}

pub fn parse(text: &str) -> Vec<(usize, Entry)> {
    let mut entries: Vec<(usize, Entry)> = Vec::new();
    let mut in_spoiler = false;
    for (index, line) in text.lines().enumerate() {
        let mut line = line.trim().trim_start_matches('\u{feff}');
        if !in_spoiler && let Some(rest) = line.strip_prefix(SPOILER) {
            (line, in_spoiler) = (rest.trim_start(), true);
        }
        if in_spoiler && let Some(rest) = line.strip_suffix(SPOILER) {
            (line, in_spoiler) = (rest.trim_end(), false);
        }
        if line.is_empty() {
            continue;
        }
        let entry = read(line);
        if entry == Entry::Unknown || entries.iter().all(|(_, known)| *known != entry) {
            entries.push((index + 1, entry));
        }
    }
    entries.sort_by_key(|(_, entry)| matches!(entry, Entry::Login { .. }));
    entries
}

fn read(line: &str) -> Entry {
    let start = line.find(WARNING).unwrap_or(0);
    if let Some(cookie) = clean_cookie(&line[start..]) {
        let before = line[..start].trim_end();
        let password = before
            .strip_suffix(SPOILER)
            .unwrap_or(before)
            .trim_end_matches([':', ' ', '\t', '"'])
            .split_once(':')
            .map(|(_, password)| password.to_owned())
            .filter(|password| !password.is_empty());
        return Entry::Cookie { cookie, password };
    }
    match line.split_once(':') {
        Some((username, password)) if is_username(username.trim()) && !password.is_empty() => {
            Entry::Login {
                username: username.trim().to_owned(),
                password: password.to_owned(),
            }
        }
        _ => Entry::Unknown,
    }
}

fn is_username(text: &str) -> bool {
    let allowed =
        |it: char| it.is_ascii_alphanumeric() || matches!(it, '_' | '@' | '.' | '+' | '-');
    (3..=100).contains(&text.len()) && text.chars().all(allowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie(letter: &str) -> String {
        format!(
            "_|WARNING:-DO-NOT-SHARE-THIS.--Sharing.|_{}",
            letter.repeat(200)
        )
    }

    fn just(cookie: &str) -> Entry {
        Entry::Cookie {
            cookie: cookie.into(),
            password: None,
        }
    }

    #[test]
    fn reads_many_cookies_and_logins_at_once() {
        let (a, b, c) = (cookie("A"), cookie("B"), "D".repeat(200));
        let text = format!(
            "{a}\r\n\r\n  .ROBLOSECURITY={b};\nfirst_user:pa:ss word\nsecond:hunter22:{}\n{c}\n{a}\nwhat is this\n",
            cookie("C")
        );
        assert_eq!(
            parse(&text),
            [
                (1, just(&a)),
                (3, just(&b)),
                (
                    5,
                    Entry::Cookie {
                        cookie: cookie("C"),
                        password: Some("hunter22".into())
                    }
                ),
                (6, just(&c)),
                (8, Entry::Unknown),
                (
                    4,
                    Entry::Login {
                        username: "first_user".into(),
                        password: "pa:ss word".into()
                    }
                ),
            ]
        );
    }

    #[test]
    fn reads_what_discord_hid_as_a_spoiler() {
        let (a, b, c) = (cookie("A"), cookie("B"), cookie("C"));
        let login = |username: &str, password: &str| Entry::Login {
            username: username.into(),
            password: password.into(),
        };
        let with_password = Entry::Cookie {
            cookie: c.clone(),
            password: Some("hunter22".into()),
        };
        let text = format!("||{a}||\n|| {b} ||\nthird:hunter22:||{c}||\n||fourth:pa||ss||");
        assert_eq!(
            parse(&text),
            [
                (1, just(&a)),
                (2, just(&b)),
                (3, with_password),
                (4, login("fourth", "pa||ss"))
            ]
        );
        let text = format!("||{a}\n{b}||\n||\nfirst:pass\nsecond:word\n||\nthird:ends||");
        assert_eq!(
            parse(&text),
            [
                (1, just(&a)),
                (2, just(&b)),
                (4, login("first", "pass")),
                (5, login("second", "word")),
                (7, login("third", "ends||"))
            ]
        );
    }

    #[test]
    fn ignores_nothing_but_blank_lines() {
        assert!(parse(" \n\n").is_empty());
        assert_eq!(parse("a:b"), [(1, Entry::Unknown)]);
        assert_eq!(parse("name:"), [(1, Entry::Unknown)]);
    }
}
