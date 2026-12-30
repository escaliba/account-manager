use crate::roblox::clean_cookie;

const WARNING: &str = "_|WARNING";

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
    for (index, line) in text.lines().enumerate() {
        let line = line.trim().trim_start_matches('\u{feff}');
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
        let password = line[..start]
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
    fn ignores_nothing_but_blank_lines() {
        assert!(parse(" \n\n").is_empty());
        assert_eq!(parse("a:b"), [(1, Entry::Unknown)]);
        assert_eq!(parse("name:"), [(1, Entry::Unknown)]);
    }
}
