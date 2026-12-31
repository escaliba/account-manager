use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use reqwest::header::{COOKIE, HeaderMap, REFERER, RETRY_AFTER, SET_COOKIE};
use reqwest::{Client, RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::time::sleep;
use url::Url;

use crate::error::{Error, Result};
use crate::journal;
use crate::target::{Share, Target, is_code, is_job_id};

pub const COOKIE_NAME: &str = ".ROBLOSECURITY";
const TICKET_URL: &str = "https://auth.roblox.com/v1/authentication-ticket/";
const SHARE_URL: &str = "https://apis.roblox.com/sharelinks/v1/resolve-link";
const PRESENCE_URL: &str = "https://presence.roblox.com/v1/presence/users";
const USERNAMES_URL: &str = "https://users.roblox.com/v1/usernames/users";
const USER_URL: &str = "https://users.roblox.com/v1/users/authenticated";
const SEARCH_URL: &str = "https://apis.roblox.com/search-api/omni-search";
const GAMES_URL: &str = "https://games.roblox.com/v1/games";
const AVATAR_URL: &str = "https://thumbnails.roblox.com/v1/users/avatar-headshot";
const ICON_URL: &str = "https://thumbnails.roblox.com/v1/places/gameicons";
const BATCH_URL: &str = "https://thumbnails.roblox.com/v1/batch";
const IDS_PER_REQUEST: usize = 50;
pub const FACES_PER_REQUEST: usize = 100;
const NEWS_AFTER: Duration = Duration::from_secs(600);
const ONLINE: u8 = 1;
const IN_GAME: u8 = 2;
const IN_STUDIO: u8 = 3;
const LARGEST_PICTURE: u64 = 256 * 1024;
const DRAWING_WAITS: [Duration; 3] = [
    Duration::ZERO,
    Duration::from_secs(2),
    Duration::from_secs(4),
];
const READ_RETRIES: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(6),
];

pub struct Roblox {
    client: Client,
    csrf: Mutex<HashMap<String, String>>,
    universes: Mutex<HashMap<u64, u64>>,
    names: Mutex<HashMap<u64, (Universe, Instant)>>,
    icons: Mutex<HashMap<u64, String>>,
    faces: Mutex<HashMap<u64, (String, Instant)>>,
}

#[derive(Deserialize)]
pub struct User {
    pub id: u64,
    pub name: String,
    #[serde(rename = "displayName")]
    pub display_name: String,
}

pub struct Found {
    pub place_id: u64,
    pub name: String,
    pub players: u64,
}

#[derive(Clone)]
pub struct Universe {
    pub name: String,
    pub root_place_id: u64,
}

#[derive(Deserialize)]
struct List<T> {
    data: Vec<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Thumbnail {
    target_id: u64,
    #[serde(default)]
    state: String,
    image_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaceUniverse {
    universe_id: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UniverseDetails {
    id: u64,
    name: String,
    root_place_id: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Search {
    search_results: Vec<SearchGroup>,
}

#[derive(Deserialize)]
struct SearchGroup {
    #[serde(default)]
    contents: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchGame {
    name: String,
    root_place_id: u64,
    #[serde(default)]
    player_count: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Shared {
    private_server_invite_data: Option<ServerInvite>,
    experience_invite_data: Option<GameInvite>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ServerInvite {
    status: Option<String>,
    universe_id: Option<u64>,
    link_code: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GameInvite {
    status: Option<String>,
    place_id: Option<u64>,
    instance_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Presences {
    user_presences: Vec<Presence>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Presence {
    #[serde(rename = "userPresenceType")]
    pub kind: u8,
    #[serde(rename = "lastLocation", default)]
    pub last_location: String,
    #[serde(rename = "gameId", default)]
    pub job_id: Option<String>,
    #[serde(rename = "placeId", default)]
    pub place_id: Option<u64>,
    #[serde(rename = "rootPlaceId", default)]
    pub root_place_id: Option<u64>,
}

impl Presence {
    pub fn is_online(&self) -> bool {
        self.kind == ONLINE
    }

    pub fn is_playing(&self) -> bool {
        self.kind == IN_GAME
    }

    pub fn in_studio(&self) -> bool {
        self.kind == IN_STUDIO
    }

    pub fn game(&self) -> Option<String> {
        (!self.last_location.is_empty()).then(|| self.last_location.clone())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Server {
    #[serde(rename(deserialize = "id"))]
    pub job_id: String,
    #[serde(default)]
    pub playing: u32,
    #[serde(rename(deserialize = "maxPlayers"), default)]
    pub most: u32,
    #[serde(default)]
    pub ping: Option<f64>,
    #[serde(rename(deserialize = "playerTokens"), default, skip_serializing)]
    pub players: Vec<String>,
}

pub struct ServerQuery<'a> {
    pub place_id: u64,
    pub fullest: bool,
    pub with_full: bool,
    pub cursor: Option<&'a str>,
}

#[derive(Clone, Copy)]
pub enum Face<'a> {
    User(u64),
    Player(&'a str),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Drawn {
    request_id: String,
    image_url: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct ServerPage {
    #[serde(rename(deserialize = "data"))]
    pub servers: Vec<Server>,
    #[serde(rename(deserialize = "nextPageCursor"))]
    pub next: Option<String>,
}

impl Roblox {
    pub fn new() -> Result<Self> {
        Ok(Self {
            client: Client::builder()
                .timeout(Duration::from_secs(20))
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            csrf: Mutex::default(),
            universes: Mutex::default(),
            names: Mutex::default(),
            icons: Mutex::default(),
            faces: Mutex::default(),
        })
    }

    pub async fn user(&self, cookie: &str) -> Result<User> {
        let request = signed(self.client.get(USER_URL), cookie);
        self.read(request, "checking the account").await
    }

    pub async fn user_id(&self, username: &str) -> Result<u64> {
        let response = self
            .client
            .post(USERNAMES_URL)
            .json(&json!({ "usernames": [username], "excludeBannedUsers": false }))
            .send()
            .await?;
        let found: List<User> = accepted(response, "finding the user")?.json().await?;
        found
            .data
            .first()
            .map(|user| user.id)
            .ok_or_else(|| Error::UnknownUser(username.to_owned()))
    }

    pub async fn servers(
        &self,
        ask: &ServerQuery<'_>,
        cookie: Option<&mut String>,
    ) -> Result<ServerPage> {
        let url = format!("{GAMES_URL}/{}/servers/Public", ask.place_id);
        let mut query = vec![
            ("sortOrder", if ask.fullest { "Desc" } else { "Asc" }),
            (
                "excludeFullGames",
                if ask.with_full { "false" } else { "true" },
            ),
            ("limit", "100"),
        ];
        query.extend(ask.cursor.map(|cursor| ("cursor", cursor)));
        let request = self.client.get(address(&url, &query));
        let request = match &cookie {
            Some(cookie) => signed(request, cookie),
            None => request,
        };
        let response = request.send().await?;
        if let (Some(cookie), Some(fresh)) = (cookie, rotated(response.headers())) {
            lock(&self.csrf).remove(cookie);
            *cookie = fresh;
        }
        let response = accepted(response, "loading servers")?;
        let mut page: ServerPage = response.json().await?;
        page.servers.retain(|server| is_job_id(&server.job_id));
        Ok(page)
    }

    pub async fn faces(
        &self,
        cookie: &mut String,
        whose: &[Face<'_>],
    ) -> Result<Vec<Option<String>>> {
        let wanted: Vec<Value> = whose
            .iter()
            .enumerate()
            .map(|(at, face)| {
                let (key, id) = match face {
                    Face::User(user_id) => ("targetId", json!(user_id)),
                    Face::Player(token) => ("token", json!(token)),
                };
                json!({ "requestId": at.to_string(), key: id, "type": "AvatarHeadShot",
                    "size": "48x48", "format": "png", "isCircular": false })
            })
            .collect();
        let response = self
            .post(BATCH_URL, cookie, &json!(wanted), "comparing avatars")
            .await?;
        let page: List<Drawn> = response.json().await?;
        Ok(in_order(page.data, whose.len()))
    }

    pub async fn presence(&self, cookie: &mut String, user_id: u64) -> Result<Presence> {
        let body = json!({ "userIds": [user_id] });
        let response = self
            .post(PRESENCE_URL, cookie, &body, "checking where they are")
            .await?;
        let found: Presences = response.json().await?;
        found
            .user_presences
            .into_iter()
            .next()
            .ok_or(Error::NoPresence)
    }

    pub async fn ticket(&self, cookie: &mut String) -> Result<String> {
        let response = self
            .post(TICKET_URL, cookie, &json!({}), "asking for a login ticket")
            .await?;
        header(response.headers(), "rbx-authentication-ticket").ok_or(Error::NoTicket)
    }

    pub async fn open_share(&self, cookie: &mut String, code: &str, kind: Share) -> Result<Target> {
        let link_type = match kind {
            Share::Server => "Server",
            Share::Invite => "ExperienceInvite",
        };
        let body = json!({ "linkId": code, "linkType": link_type });
        let response = self
            .post(SHARE_URL, cookie, &body, "opening the server link")
            .await?;
        let shared: Shared = response.json().await?;
        match kind {
            Share::Server => {
                let (universe_id, link_code) = server_invite(shared).ok_or(Error::BadLink)?;
                let universes = self.universes(&[universe_id]).await?;
                let universe = universes.get(&universe_id).ok_or(Error::BadLink)?;
                Ok(Target::Private {
                    place_id: universe.root_place_id,
                    access_code: None,
                    link_code: Some(link_code),
                })
            }
            Share::Invite => game_invite(shared).ok_or(Error::BadLink),
        }
    }

    pub async fn universe_of(&self, place_id: u64) -> Result<Option<u64>> {
        if let Some(known) = lock(&self.universes).get(&place_id) {
            return Ok(Some(*known));
        }
        let address = format!("https://apis.roblox.com/universes/v1/places/{place_id}/universe");
        let address = Url::parse(&address).expect("the universe address is valid");
        let request = self.client.get(address);
        let found: PlaceUniverse = self.read(request, "finding the game").await?;
        if let Some(universe_id) = found.universe_id {
            lock(&self.universes).insert(place_id, universe_id);
        }
        Ok(found.universe_id)
    }

    pub async fn universes(&self, universe_ids: &[u64]) -> Result<HashMap<u64, Universe>> {
        let (mut found, missing) = recent(&self.names, universe_ids);
        for ids in missing.chunks(IDS_PER_REQUEST) {
            let address = address(GAMES_URL, &[("universeIds", &joined(ids))]);
            let request = self.client.get(address);
            let page: List<UniverseDetails> = self.read(request, "loading game names").await?;
            let fresh = page.data.into_iter().map(|details| {
                let universe = Universe {
                    name: details.name,
                    root_place_id: details.root_place_id,
                };
                (details.id, universe)
            });
            keep(&self.names, &mut found, fresh.collect());
        }
        Ok(found)
    }

    pub async fn search(&self, query: &str) -> Result<Vec<Found>> {
        let session = rand::random::<u32>().to_string();
        let address = address(
            SEARCH_URL,
            &[
                ("searchQuery", query),
                ("pageType", "all"),
                ("sessionId", &session),
            ],
        );
        let page: Search = self.read(self.client.get(address), "searching").await?;
        Ok(page
            .search_results
            .into_iter()
            .flat_map(|group| group.contents)
            .filter_map(|content| serde_json::from_value::<SearchGame>(content).ok())
            .map(|game| Found {
                place_id: game.root_place_id,
                name: game.name,
                players: game.player_count,
            })
            .collect())
    }

    pub async fn avatars(&self, user_ids: &[u64]) -> Result<HashMap<u64, String>> {
        let (mut found, missing) = recent(&self.faces, user_ids);
        let fresh = self
            .thumbnails(AVATAR_URL, "userIds", "60x60", &missing)
            .await?;
        keep(&self.faces, &mut found, fresh);
        Ok(found)
    }

    pub async fn icons(&self, place_ids: &[u64]) -> Result<HashMap<u64, String>> {
        let missing: Vec<u64> = {
            let known = lock(&self.icons);
            place_ids
                .iter()
                .copied()
                .filter(|id| !known.contains_key(id))
                .collect()
        };
        let found = self
            .thumbnails(ICON_URL, "placeIds", "50x50", &missing)
            .await?;
        let mut known = lock(&self.icons);
        known.extend(found);
        Ok(place_ids
            .iter()
            .filter_map(|id| Some((*id, known.get(id)?.clone())))
            .collect())
    }

    pub fn picture(&self, address: String) -> impl Future<Output = Option<Vec<u8>>> + Send + use<> {
        let client = self.client.clone();
        async move {
            let address = Url::parse(&address).ok()?;
            if !address.host_str()?.ends_with(".rbxcdn.com") {
                return None;
            }
            let response = client.get(address).send().await.ok()?;
            let small = response
                .content_length()
                .is_some_and(|size| size <= LARGEST_PICTURE);
            if !response.status().is_success() || !small {
                return None;
            }
            Some(response.bytes().await.ok()?.to_vec())
        }
    }

    async fn thumbnails(
        &self,
        url: &str,
        key: &str,
        size: &str,
        ids: &[u64],
    ) -> Result<HashMap<u64, String>> {
        let mut images = HashMap::new();
        let mut missing = ids.to_vec();
        for wait in DRAWING_WAITS {
            sleep(wait).await;
            let mut drawing = Vec::new();
            for ids in missing.chunks(IDS_PER_REQUEST) {
                let address = address(
                    url,
                    &[(key, &joined(ids)), ("size", size), ("format", "Png")],
                );
                let request = self.client.get(address);
                let page: List<Thumbnail> = self.read(request, "loading pictures").await?;
                for picture in page.data {
                    match picture.image_url {
                        _ if picture.state == "Pending" => drawing.push(picture.target_id),
                        Some(address) => drop(images.insert(picture.target_id, address)),
                        None => {}
                    }
                }
            }
            if drawing.is_empty() {
                break;
            }
            missing = drawing;
        }
        Ok(images)
    }

    async fn read<T: DeserializeOwned>(
        &self,
        request: RequestBuilder,
        action: &'static str,
    ) -> Result<T> {
        let mut waits = READ_RETRIES.into_iter();
        loop {
            let request = request.try_clone().expect("a read has no body");
            let response = request.send().await?;
            match (accepted(response, action), waits.next()) {
                (Err(Error::RateLimited(after)), Some(wait)) => {
                    sleep(after.unwrap_or(wait).min(Duration::from_secs(20))).await;
                }
                (response, _) => return Ok(response?.json().await?),
            }
        }
    }

    async fn post(
        &self,
        url: &str,
        cookie: &mut String,
        body: &Value,
        action: &'static str,
    ) -> Result<Response> {
        let mut csrf = lock(&self.csrf).get(cookie).cloned();
        let mut retried = false;
        loop {
            let mut request = signed(self.client.post(url), cookie)
                .header(REFERER, "https://www.roblox.com/")
                .json(body);
            if let Some(csrf) = &csrf {
                request = request.header("x-csrf-token", csrf);
            }
            let response = request.send().await?;
            let fresh = header(response.headers(), "x-csrf-token");
            if let Some(rotated) = rotated(response.headers()) {
                lock(&self.csrf).remove(cookie);
                *cookie = rotated;
            }
            if fresh.is_some() {
                csrf = fresh.clone();
            }
            if let Some(csrf) = &csrf {
                lock(&self.csrf).insert(cookie.clone(), csrf.clone());
            }
            if response.status() == StatusCode::FORBIDDEN && fresh.is_some() && !retried {
                retried = true;
                continue;
            }
            return accepted(response, action);
        }
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

fn in_order(drawn: Vec<Drawn>, count: usize) -> Vec<Option<String>> {
    let mut faces = vec![None; count];
    for it in drawn {
        let at = it.request_id.parse().ok();
        if let Some(face) = at.and_then(|at: usize| faces.get_mut(at)) {
            // the same picture comes from different hosts
            *face = it
                .image_url
                .and_then(|url| Some(Url::parse(&url).ok()?.path().to_owned()));
        }
    }
    faces
}

type Recent<T> = Mutex<HashMap<u64, (T, Instant)>>;

fn recent<T: Clone>(kept: &Recent<T>, ids: &[u64]) -> (HashMap<u64, T>, Vec<u64>) {
    let kept = lock(kept);
    let mut found = HashMap::new();
    let mut missing = Vec::new();
    for id in ids {
        match kept.get(id).filter(|(_, at)| at.elapsed() < NEWS_AFTER) {
            Some((known, _)) => drop(found.insert(*id, known.clone())),
            None => missing.push(*id),
        }
    }
    (found, missing)
}

fn keep<T: Clone>(kept: &Recent<T>, found: &mut HashMap<u64, T>, fresh: HashMap<u64, T>) {
    let now = Instant::now();
    lock(kept).extend(fresh.iter().map(|(id, it)| (*id, (it.clone(), now))));
    found.extend(fresh);
}

fn address(url: &str, query: &[(&str, &str)]) -> Url {
    Url::parse_with_params(url, query).expect("the address is valid")
}

fn joined(ids: &[u64]) -> String {
    let ids: Vec<String> = ids.iter().map(u64::to_string).collect();
    ids.join(",")
}

fn is_valid(status: &Option<String>) -> bool {
    status
        .as_deref()
        .is_some_and(|status| status.eq_ignore_ascii_case("valid"))
}

fn server_invite(shared: Shared) -> Option<(u64, String)> {
    let invite = shared.private_server_invite_data?;
    let link_code = invite.link_code.filter(|code| is_code(code))?;
    is_valid(&invite.status).then_some((invite.universe_id?, link_code))
}

fn game_invite(shared: Shared) -> Option<Target> {
    let invite = shared.experience_invite_data?;
    let job_id = invite.instance_id.filter(|job| is_job_id(job))?;
    is_valid(&invite.status).then_some(Target::Place {
        place_id: invite.place_id?,
        job_id: Some(job_id),
    })
}

pub fn clean_cookie(pasted: &str) -> Option<String> {
    let text = pasted.trim().trim_matches(['"', '\'', '|', '`']);
    let value = text
        .strip_prefix(COOKIE_NAME)
        .and_then(|rest| rest.trim_start().strip_prefix('='))
        .unwrap_or(text)
        .trim()
        .trim_end_matches(';');
    let usable = |byte: u8| byte.is_ascii_graphic() && !matches!(byte, b';' | b',' | b'"');
    (value.len() > 100 && value.bytes().all(usable)).then(|| value.to_owned())
}

fn signed(request: RequestBuilder, cookie: &str) -> RequestBuilder {
    request.header(COOKIE, format!("{COOKIE_NAME}={cookie}"))
}

fn accepted(response: Response, action: &'static str) -> Result<Response> {
    journal::detail(|| {
        let (address, status) = (response.url(), response.status().as_u16());
        let host = address.host_str().unwrap_or_default();
        format!("{status} {host}{} ({action})", address.path())
    });
    match response.status() {
        status if status.is_success() => Ok(response),
        StatusCode::UNAUTHORIZED => Err(Error::SignedOut),
        StatusCode::TOO_MANY_REQUESTS => {
            let seconds = |name| header(response.headers(), name)?.parse().ok();
            let wait = seconds(RETRY_AFTER.as_str()).or(seconds("x-ratelimit-reset"));
            Err(Error::RateLimited(wait.map(Duration::from_secs)))
        }
        status => Err(Error::Roblox {
            status: status.as_u16(),
            action,
        }),
    }
}

fn header(headers: &HeaderMap, name: &str) -> Option<String> {
    let value = headers.get(name)?.to_str().ok()?;
    (!value.is_empty()).then(|| value.to_owned())
}

fn rotated(headers: &HeaderMap) -> Option<String> {
    headers.get_all(SET_COOKIE).iter().find_map(|value| {
        let (name, rest) = value.to_str().ok()?.split_once('=')?;
        let cookie = rest.split(';').next()?.trim();
        (name.trim() == COOKIE_NAME && cookie.len() > 100).then(|| cookie.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    fn set_cookie(value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.append(SET_COOKIE, HeaderValue::from_static("other=1; path=/"));
        headers.append(SET_COOKIE, HeaderValue::from_str(value).unwrap());
        headers
    }

    #[test]
    fn picks_up_a_rotated_cookie() {
        let cookie = "a".repeat(200);
        let headers = set_cookie(&format!(
            "{COOKIE_NAME}={cookie}; domain=.roblox.com; HttpOnly"
        ));
        assert_eq!(rotated(&headers), Some(cookie));
    }

    #[test]
    fn ignores_a_cleared_cookie() {
        assert_eq!(
            rotated(&set_cookie(&format!("{COOKIE_NAME}=; path=/"))),
            None
        );
    }

    #[test]
    fn accepts_a_cookie_however_it_was_copied() {
        let cookie = format!("_|WARNING:-DO-NOT-SHARE-THIS.|_{}", "A1".repeat(100));
        for pasted in [
            cookie.clone(),
            format!("  {cookie}\r\n"),
            format!("\"{cookie}\""),
            format!("||{cookie}||"),
            format!("`{cookie}`"),
            format!("{COOKIE_NAME}={cookie};"),
        ] {
            assert_eq!(clean_cookie(&pasted), Some(cookie.clone()), "{pasted}");
        }
    }

    #[test]
    fn refuses_text_that_is_not_one_cookie() {
        let cookie = "A1".repeat(100);
        assert_eq!(clean_cookie(""), None);
        assert_eq!(clean_cookie("too-short"), None);
        assert_eq!(clean_cookie(&format!("{cookie}\r\nX-Extra: 1")), None);
        assert_eq!(clean_cookie(&format!("{cookie}; other=1")), None);
    }

    #[test]
    fn reads_share_links_only_while_they_are_valid() {
        let reply = |status: &str| -> Shared {
            serde_json::from_value(json!({
                "experienceInviteData": null,
                "privateServerInviteData": {
                    "status": status, "ownerUserId": 1, "universeId": 13058, "linkCode": "123"
                }
            }))
            .unwrap()
        };
        assert_eq!(server_invite(reply("Valid")), Some((13058, "123".into())));
        assert_eq!(server_invite(reply("Expired")), None);
        assert_eq!(game_invite(reply("Valid")), None);
    }

    #[tokio::test]
    #[ignore = "talks to Roblox"]
    async fn live_public_lookups_work_without_an_account() {
        let roblox = Roblox::new().unwrap();
        let (avatars, user_id, universe_id, icons, found) = tokio::join!(
            roblox.avatars(&[1, 156]),
            roblox.user_id("builderman"),
            roblox.universe_of(1818),
            roblox.icons(&[1818]),
            roblox.search("rogue lineage"),
        );
        let avatars = avatars.unwrap();
        assert!(avatars[&1].starts_with("https://") && avatars[&1].contains(".rbxcdn.com/"));
        assert!(avatars.contains_key(&156));
        assert_eq!(user_id.unwrap(), 156);
        let universe_id = universe_id.unwrap().unwrap();
        let universes = roblox.universes(&[universe_id]).await.unwrap();
        assert_eq!(universes[&universe_id].root_place_id, 1818);
        assert!(icons.unwrap()[&1818].contains(".rbxcdn.com/"));
        assert!(found.unwrap().iter().any(|it| it.place_id == 3016661674));
    }

    #[test]
    fn reads_what_roblox_says_an_account_is_doing() {
        let reply = json!({ "userPresences": [
            { "userPresenceType": 2, "lastLocation": "Crossroads", "placeId": 1818, "rootPlaceId": 1818,
              "gameId": "0f7d2691-d8c3-4f57-9dad-5a61e875c45b", "universeId": 13058, "userId": 1 },
            { "userPresenceType": 0, "lastLocation": "", "placeId": null, "rootPlaceId": null,
              "gameId": null, "universeId": null, "userId": 2 }
        ] });
        let found: Presences = serde_json::from_value(reply).unwrap();
        let [playing, offline] = &found.user_presences[..] else {
            panic!()
        };
        assert!(playing.is_playing() && playing.job_id.is_some());
        assert_eq!(playing.game().as_deref(), Some("Crossroads"));
        assert!(!offline.is_playing() && !offline.is_online());
        assert_eq!(offline.game(), None);
    }

    #[test]
    fn player_tokens_are_read_but_never_shown() {
        let reply = json!({ "nextPageCursor": "next", "data": [
            { "id": "0f7d2691-d8c3-4f57-9dad-5a61e875c45b", "maxPlayers": 12, "playing": 2,
              "playerTokens": ["A", "B"], "players": [], "fps": 60.0, "ping": 87 },
            { "id": "1f7d2691-d8c3-4f57-9dad-5a61e875c45b", "maxPlayers": 12 }
        ] });
        let page: ServerPage = serde_json::from_value(reply).unwrap();
        assert_eq!(page.servers[0].players, ["A", "B"]);
        assert!(page.servers[1].players.is_empty());
        let shown = serde_json::to_string(&page.servers).unwrap();
        assert!(shown.contains("\"most\":12") && !shown.contains("players"));
    }

    #[test]
    fn faces_are_compared_whatever_host_they_come_from() {
        let drawn = |id: &str, url: Option<&str>| Drawn {
            request_id: id.into(),
            image_url: url.map(str::to_owned),
        };
        let faces = in_order(
            vec![
                drawn("2", Some("https://t3.rbxcdn.com/30DAY-Avatar-AB-Png/48/48")),
                drawn("0", Some("https://tr.rbxcdn.com/30DAY-Avatar-AB-Png/48/48")),
                drawn("1", None),
                drawn("9", Some("https://tr.rbxcdn.com/x")),
                drawn("no", Some("https://tr.rbxcdn.com/x")),
            ],
            3,
        );
        assert!(faces[0].is_some() && faces[0] == faces[2] && faces[1].is_none());
    }

    #[test]
    fn known_names_are_only_asked_for_again_when_they_are_old() {
        let kept: Recent<String> = Mutex::default();
        let (mut found, missing) = recent(&kept, &[1, 2]);
        assert!(found.is_empty() && missing == [1, 2]);
        keep(&kept, &mut found, HashMap::from([(1, "One".to_owned())]));
        assert_eq!(found[&1], "One");
        let (found, missing) = recent(&kept, &[1, 2]);
        assert!(found.len() == 1 && missing == [2]);
        let old = Instant::now().checked_sub(NEWS_AFTER).unwrap();
        lock(&kept).get_mut(&1).unwrap().1 = old;
        assert_eq!(recent(&kept, &[1]).1, [1]);
    }

    #[tokio::test]
    #[ignore = "talks to Roblox"]
    async fn live_servers_come_sorted_and_with_room() {
        let roblox = Roblox::new().unwrap();
        let ask = ServerQuery {
            place_id: 1818,
            fullest: true,
            with_full: false,
            cursor: None,
        };
        let page = roblox.servers(&ask, None).await.unwrap();
        assert!(!page.servers.is_empty());
        assert!(page.servers.iter().all(|it| it.playing < it.most));
        assert!(page.servers.is_sorted_by(|a, b| a.playing >= b.playing));
    }

    #[tokio::test]
    #[ignore = "talks to Roblox"]
    async fn live_unknown_names_and_places_are_not_found() {
        let roblox = Roblox::new().unwrap();
        assert!(matches!(
            roblox.user_id("no_such_user_9f3k2").await,
            Err(Error::UnknownUser(_))
        ));
        assert_eq!(roblox.universe_of(99999999999999).await.unwrap(), None);
    }

    #[tokio::test]
    #[ignore = "talks to Roblox"]
    async fn live_bad_cookie_reads_as_signed_out() {
        let roblox = Roblox::new().unwrap();
        assert!(matches!(roblox.user("bad").await, Err(Error::SignedOut)));
        let mut cookie = "bad".to_owned();
        let ticket = roblox.ticket(&mut cookie).await;
        assert!(matches!(ticket, Err(Error::SignedOut)), "{ticket:?}");
        let share = roblox.open_share(&mut cookie, "abc", Share::Server).await;
        assert!(matches!(share, Err(Error::SignedOut)), "{share:?}");
        let presence = roblox.presence(&mut cookie, 1).await;
        assert!(matches!(presence, Err(Error::SignedOut)), "{presence:?}");
    }
}
