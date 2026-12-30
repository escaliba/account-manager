use std::collections::HashMap;

use url::Url;
use url::form_urlencoded;

use crate::error::{Error, Result};

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Place {
        place_id: u64,
        job_id: Option<String>,
    },
    Private {
        place_id: u64,
        access_code: Option<String>,
        link_code: Option<String>,
    },
    User(u64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Share {
    Server,
    Invite,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Destination {
    Ready(Target),
    Shared { code: String, kind: Share },
}

pub fn parse(place: &str, job: &str) -> Result<Destination> {
    let job = job.trim();
    if job.is_empty() {
        return parse_place(place);
    }
    if job.contains("roblox.com/") {
        return parse_place(job);
    }
    if !is_job_id(job) {
        return Err(Error::BadJob);
    }
    match parse_place(place)? {
        Destination::Ready(Target::Place { place_id, .. }) => {
            Ok(Destination::Ready(Target::Place {
                place_id,
                job_id: Some(job.to_owned()),
            }))
        }
        _ => Err(Error::BadJob),
    }
}

pub fn parse_place(text: &str) -> Result<Destination> {
    let text = text.trim();
    if let Some(place_id) = place_number(text) {
        return Ok(Destination::Ready(Target::Place {
            place_id,
            job_id: None,
        }));
    }
    let lower = text.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("roblox:") {
        let rest = &text[text.len() - rest.len()..];
        let query = rest.rsplit(['/', '?']).next().unwrap_or(rest);
        return from_query(None, &fields(query));
    }
    let address = if lower.starts_with("https://") || lower.starts_with("http://") {
        Url::parse(text)
    } else {
        Url::parse(&format!("https://{text}"))
    };
    let address = address.map_err(|_| Error::BadPlace)?;
    if !address
        .host_str()
        .is_some_and(|host| host == "roblox.com" || host.ends_with(".roblox.com"))
    {
        return Err(Error::BadPlace);
    }
    let query = fields(address.query().unwrap_or_default());
    let path: Vec<&str> = address
        .path()
        .split('/')
        .filter(|it| !it.is_empty())
        .collect();
    if path
        .iter()
        .any(|part| matches!(*part, "share" | "share-links"))
    {
        return shared(&query);
    }
    let place_id = path
        .iter()
        .position(|part| *part == "games")
        .and_then(|at| place_number(path.get(at + 1)?));
    from_query(place_id, &query)
}

fn from_query(place_id: Option<u64>, query: &HashMap<String, String>) -> Result<Destination> {
    let find = |names: &[&str]| {
        names
            .iter()
            .find_map(|name| query.get(*name))
            .filter(|value| !value.is_empty())
    };
    let place_id = place_id
        .or_else(|| place_number(find(&["placeid"])?))
        .ok_or(Error::BadPlace)?;
    let access_code = find(&["accesscode"]);
    let link_code = find(&["privateserverlinkcode", "linkcode"]);
    if access_code.is_some() || link_code.is_some() {
        if !access_code
            .into_iter()
            .chain(link_code)
            .all(|it| is_code(it))
        {
            return Err(Error::BadLink);
        }
        return Ok(Destination::Ready(Target::Private {
            place_id,
            access_code: access_code.cloned(),
            link_code: link_code.cloned(),
        }));
    }
    let job_id = find(&["gameinstanceid", "gameid"]);
    if job_id.is_some_and(|job| !is_job_id(job)) {
        return Err(Error::BadJob);
    }
    Ok(Destination::Ready(Target::Place {
        place_id,
        job_id: job_id.cloned(),
    }))
}

fn shared(query: &HashMap<String, String>) -> Result<Destination> {
    let code = query
        .get("code")
        .filter(|code| is_code(code))
        .ok_or(Error::BadLink)?;
    let kind = match query.get("type").map(|kind| kind.to_ascii_lowercase()) {
        Some(kind) if kind == "server" => Share::Server,
        Some(kind) if kind == "experienceinvite" => Share::Invite,
        _ => return Err(Error::BadLink),
    };
    Ok(Destination::Shared {
        code: code.clone(),
        kind,
    })
}

fn fields(query: &str) -> HashMap<String, String> {
    form_urlencoded::parse(query.as_bytes())
        .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_owned()))
        .collect()
}

fn place_number(text: &str) -> Option<u64> {
    // the page keeps numbers as doubles, so anything larger would lose digits
    const LARGEST: u64 = 1 << 53;
    let digits = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    digits
        .then(|| text.parse().ok())?
        .filter(|id| (1..LARGEST).contains(id))
}

pub fn is_code(text: &str) -> bool {
    let allowed = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_');
    (1..=128).contains(&text.len()) && text.bytes().all(allowed)
}

pub fn is_job_id(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const JOB: &str = "0f7d2691-d8c3-4f57-9dad-5a61e875c45b";

    fn place(place_id: u64, job_id: Option<&str>) -> Destination {
        Destination::Ready(Target::Place {
            place_id,
            job_id: job_id.map(str::to_owned),
        })
    }

    fn private(place_id: u64, link_code: &str) -> Destination {
        Destination::Ready(Target::Private {
            place_id,
            access_code: None,
            link_code: Some(link_code.to_owned()),
        })
    }

    #[test]
    fn reads_places_however_they_are_pasted() {
        for text in [
            "1818",
            "  1818 ",
            "https://www.roblox.com/games/1818/Crossroads",
            "roblox.com/games/1818",
            "https://www.roblox.com/de/games/1818/Crossroads?foo=1#!/about",
            "https://www.roblox.com/games/start?placeId=1818",
            "roblox://placeId=1818",
            "roblox://experiences/start?placeId=1818",
        ] {
            assert_eq!(parse(text, "").unwrap(), place(1818, None), "{text}");
        }
    }

    #[test]
    fn reads_every_kind_of_private_server_link() {
        assert_eq!(
            parse(
                "https://www.roblox.com/games/1818/Crossroads?privateServerLinkCode=12345678901234567890",
                ""
            )
            .unwrap(),
            private(1818, "12345678901234567890")
        );
        assert_eq!(
            parse("roblox://placeId=1818&linkCode=987", "").unwrap(),
            private(1818, "987")
        );
        assert_eq!(
            parse(
                "https://www.roblox.com/share?code=d2d2bd12b21f&type=Server",
                ""
            )
            .unwrap(),
            Destination::Shared {
                code: "d2d2bd12b21f".into(),
                kind: Share::Server
            }
        );
        assert_eq!(
            parse(
                "https://www.roblox.com/share?code=abc&type=ExperienceInvite",
                ""
            )
            .unwrap(),
            Destination::Shared {
                code: "abc".into(),
                kind: Share::Invite
            }
        );
    }

    #[test]
    fn a_server_link_works_in_the_job_field_like_ram() {
        assert_eq!(
            parse(
                "5",
                "https://www.roblox.com/games/1818/x?privateServerLinkCode=77"
            )
            .unwrap(),
            private(1818, "77")
        );
    }

    #[test]
    fn joins_one_server_by_job_id() {
        assert_eq!(parse("1818", JOB).unwrap(), place(1818, Some(JOB)));
        assert_eq!(
            parse(
                &format!("https://www.roblox.com/games/start?placeId=1818&gameInstanceId={JOB}"),
                ""
            )
            .unwrap(),
            place(1818, Some(JOB))
        );
        assert!(matches!(parse("1818", "not-a-job"), Err(Error::BadJob)));
        assert!(matches!(parse("", JOB), Err(Error::BadPlace)));
    }

    #[test]
    fn refuses_anything_else() {
        for text in [
            "",
            "0",
            "hello",
            "99999999999999999999",
            "https://evil.example/games/1818",
            "https://roblox.com.evil.example/games/1818",
            "https://www.roblox.com/home",
        ] {
            assert!(matches!(parse(text, ""), Err(Error::BadPlace)), "{text}");
        }
        assert!(matches!(
            parse(
                "https://www.roblox.com/games/1818/x?privateServerLinkCode=a%2Bb%26c",
                ""
            ),
            Err(Error::BadLink)
        ));
        assert!(matches!(
            parse("https://www.roblox.com/share?code=abc&type=Profile", ""),
            Err(Error::BadLink)
        ));
    }
}
