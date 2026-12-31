use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

const SETTLING: Duration = Duration::from_secs(5);
const TELEPORTING: Duration = Duration::from_secs(45);
// Windows can date a new file a few milliseconds before the process that made it
const CLOCK_SLACK: Duration = Duration::from_millis(500);
const HEAD: u64 = 2 * 1024 * 1024;
const MOST_AT_ONCE: u64 = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub enum Dropped {
    Lost,
    Shutdown,
    Kicked,
    Elsewhere,
}

#[derive(Debug, Default)]
pub struct Session {
    pub place_id: Option<u64>,
    pub job_id: Option<String>,
    pub joined_at: Option<Instant>,
    teleporting: bool,
    dropped: Option<(Dropped, Instant)>,
}

impl Session {
    fn read(&mut self, line: &str, now: Instant) {
        let Some((tag, text)) = line
            .find('[')
            .and_then(|at| line[at + 1..].split_once("] "))
        else {
            return;
        };
        // a game's own prints carry this tag too, so nothing else is believed from it
        if tag == "FLog::Output" {
            if let Some((job_id, place_id)) = joined(text) {
                *self = Self {
                    place_id: Some(place_id),
                    job_id: Some(job_id),
                    joined_at: Some(now),
                    ..Self::default()
                };
            }
        } else if text.contains("doTeleport:") {
            self.teleporting = true;
        } else if text.starts_with("leaveUGCGameInternal") {
            self.joined_at = None;
            self.teleporting = false;
            self.dropped = None;
        } else if let Some(why) = reason(text) {
            let (worst, since) = self.dropped.unwrap_or((why, now));
            let worst = if why > worst { why } else { worst };
            self.dropped = Some((worst, since));
        }
    }

    pub fn dropped(&self, now: Instant) -> Option<(Dropped, Instant)> {
        let (why, since) = self.dropped?;
        let wait = match self.teleporting && why < Dropped::Kicked {
            true => TELEPORTING,
            false => SETTLING,
        };
        (now >= since + wait).then_some((why, since))
    }

    pub fn is_playing(&self) -> bool {
        self.joined_at.is_some() && self.dropped.is_none()
    }

    pub fn taken_elsewhere(&mut self, now: Instant) {
        self.dropped = Some((Dropped::Elsewhere, now - SETTLING));
    }
}

fn joined(text: &str) -> Option<(String, u64)> {
    let (job_id, rest) = text.strip_prefix("! Joining game '")?.split_once('\'')?;
    let place_id = rest.trim_start().strip_prefix("place ")?;
    Some((job_id.to_owned(), place_id.split(' ').next()?.parse().ok()?))
}

fn reason(text: &str) -> Option<Dropped> {
    const CODES: [&str; 3] = [
        "Sending disconnect with reason: ",
        "Disconnection Notification. Reason: ",
        "Connection closed by server for reason: ",
    ];
    const WORDS: [&str; 2] = [
        "Lost connection with reason : ",
        "Client has been disconnected with reason: ",
    ];
    let after = |starts: &[&str]| starts.iter().find_map(|start| text.strip_prefix(start));
    if let Some(rest) = after(&CODES) {
        let digits = |part: &str| part.parse::<u32>().ok();
        return from_code(rest.split([' ', ':']).find_map(digits)?);
    }
    let words = after(&WORDS)?.to_ascii_lowercase();
    let says = |parts: &[&str]| parts.iter().any(|part| words.contains(part));
    Some(
        if says(&["another device", "different device", "(273)", "(264)"]) {
            Dropped::Elsewhere
        } else if says(&["kick", "banned"]) {
            Dropped::Kicked
        } else if says(&["shut down", "shutdown", "maintenance"]) {
            Dropped::Shutdown
        } else {
            Dropped::Lost
        },
    )
}

fn from_code(code: u32) -> Option<Dropped> {
    Some(match code {
        264 | 273 | 276 => Dropped::Elsewhere,
        267 | 268 | 281 | 282 | 286 | 287 | 515 | 523 | 524 | 533 | 600 => Dropped::Kicked,
        271 | 274 | 275 | 288 => Dropped::Shutdown,
        285 => return None,
        _ => Dropped::Lost,
    })
}

#[derive(Default)]
pub struct Follower {
    log: Option<PathBuf>,
    offset: u64,
    pub session: Session,
}

impl Follower {
    pub fn update(&mut self, folder: &Path, started: SystemTime, tracker_id: u64, user_id: u64) {
        if self.log.is_none() {
            self.log = find(folder, started, tracker_id, user_id);
        }
        let _ = self.read_new();
    }

    pub fn has_log(&self) -> bool {
        self.log.is_some()
    }

    fn read_new(&mut self) -> std::io::Result<()> {
        let Some(log) = &self.log else {
            return Ok(());
        };
        let mut file = File::open(log)?;
        file.seek(SeekFrom::Start(self.offset))?;
        let mut fresh = Vec::new();
        file.take(MOST_AT_ONCE).read_to_end(&mut fresh)?;
        let whole_lines = fresh.iter().rposition(|&byte| byte == b'\n');
        let Some(end) = whole_lines.map(|at| at + 1) else {
            return Ok(());
        };
        self.offset += end as u64;
        let now = Instant::now();
        for line in String::from_utf8_lossy(&fresh[..end]).lines() {
            self.session.read(line, now);
        }
        Ok(())
    }
}

fn find(folder: &Path, started: SystemTime, tracker_id: u64, user_id: u64) -> Option<PathBuf> {
    let mut logs: Vec<(SystemTime, PathBuf)> = fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.contains("_Player_")
                && name.ends_with("_last.log")
                && !name.contains("CrashHandler")
        })
        .filter_map(|entry| Some((entry.metadata().ok()?.created().ok()?, entry.path())))
        .filter(|(created, _)| *created + CLOCK_SLACK >= started)
        .collect();
    logs.sort();
    let marks = [
        format!("websiteBTId is {tracker_id}"),
        format!("userid:{user_id}"),
    ];
    logs.into_iter()
        .rev()
        .map(|(_, log)| log)
        .find(|log| belongs(log, &marks))
}

fn belongs(log: &Path, marks: &[String]) -> bool {
    let mut head = Vec::new();
    let read = File::open(log).and_then(|file| file.take(HEAD).read_to_end(&mut head));
    let head = String::from_utf8_lossy(&head);
    read.is_ok()
        && marks.iter().any(|mark| {
            head.match_indices(mark.as_str()).any(|(at, _)| {
                let next = head.as_bytes().get(at + mark.len());
                !next.is_some_and(u8::is_ascii_digit)
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const JOB: &str = "0d6c3f4e-5b2a-4c1d-9e8f-7a6b5c4d3e2f";
    const TELEPORT: &str =
        "[FLog::UgcExperienceController] UgcExperienceController: doTeleport: url ";
    const LEAVE: &str = "[FLog::SingleSurfaceApp] leaveUGCGameInternal";

    fn join(place_id: u64) -> String {
        format!("[FLog::Output] ! Joining game '{JOB}' place {place_id} at 10.9.2.90")
    }

    fn after(lines: &[&str]) -> Session {
        let mut session = Session::default();
        let now = Instant::now();
        session.read(&stamped(&join(1818)), now);
        for line in lines {
            session.read(&stamped(line), now);
        }
        session
    }

    fn stamped(line: &str) -> String {
        format!("2026-12-25T21:26:33.238Z,2.238265,75d884c0,6,Info {line}")
    }

    fn why(lines: &[&str], seconds: u64) -> Option<Dropped> {
        let later = Instant::now() + Duration::from_secs(seconds);
        after(lines).dropped(later).map(|(why, _)| why)
    }

    #[test]
    fn knows_which_server_a_client_is_in() {
        let session = after(&[]);
        assert_eq!(session.place_id, Some(1818));
        assert_eq!(session.job_id.as_deref(), Some(JOB));
        assert!(session.is_playing());
        assert!(!after(&[LEAVE]).is_playing());
    }

    #[test]
    fn tells_the_reasons_apart() {
        for (line, expected) in [
            (
                "[FLog::Network] Sending disconnect with reason: 277",
                Some(Dropped::Lost),
            ),
            (
                "[FLog::Network] Sending disconnect with reason: 278",
                Some(Dropped::Lost),
            ),
            (
                "[FLog::Network] Disconnection Notification. Reason: 267",
                Some(Dropped::Kicked),
            ),
            (
                "[FLog::Network] Disconnection Notification. Reason: 285",
                None,
            ),
            (
                "[FLog::Network] Disconnection Notification. Reason: 273",
                Some(Dropped::Elsewhere),
            ),
            (
                "[FLog::Network] Connection closed by server for reason: RCC: 288 (DisconnectServerShutdown)",
                Some(Dropped::Shutdown),
            ),
            (
                "[FLog::Network] Lost connection with reason : Lost connection to the game server, please reconnect",
                Some(Dropped::Lost),
            ),
            (
                "[FLog::Network] Lost connection with reason : You have been kicked from the game",
                Some(Dropped::Kicked),
            ),
            (
                "[FLog::Network] Lost connection with reason : Same account launched experience from different device. Reconnect if you prefer to use this device.",
                Some(Dropped::Elsewhere),
            ),
            (
                "[FLog::Network] Client has been disconnected with reason: You have joined a game from another device",
                Some(Dropped::Elsewhere),
            ),
            (
                "[FLog::Network] Time to disconnect replication data: 0.24",
                None,
            ),
        ] {
            assert_eq!(why(&[line], 10), expected, "{line}");
        }
    }

    #[test]
    fn opened_elsewhere_wins_over_every_other_reason() {
        let lost = "[FLog::Network] Sending disconnect with reason: 277";
        let elsewhere = "[FLog::Network] Disconnection Notification. Reason: 264";
        assert_eq!(why(&[lost, elsewhere], 10), Some(Dropped::Elsewhere));
        assert_eq!(why(&[elsewhere, lost], 10), Some(Dropped::Elsewhere));
    }

    #[test]
    fn a_teleport_is_not_a_drop() {
        let lost = "[FLog::Network] Sending disconnect with reason: 277";
        let there = join(1919);
        assert_eq!(why(&[TELEPORT, lost], 10), None);
        assert_eq!(why(&[TELEPORT, lost, &there], 100), None);
        assert_eq!(why(&[TELEPORT, lost], 100), Some(Dropped::Lost));
        assert_eq!(after(&[TELEPORT, lost, &there]).place_id, Some(1919));
    }

    #[test]
    fn text_printed_by_a_game_is_not_believed() {
        let printed = "[FLog::Output] [FLog::Network] Sending disconnect with reason: 277";
        assert_eq!(why(&[printed], 100), None);
        assert!(
            after(&["[FLog::Output] [FLog::SingleSurfaceApp] leaveUGCGameInternal"]).is_playing()
        );
    }

    fn write(path: &Path, lines: &[String]) {
        let mut file = File::options()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        for line in lines {
            writeln!(file, "{}", stamped(line)).unwrap();
        }
    }

    #[test]
    fn follows_the_log_of_the_right_client_as_it_grows() {
        let folder = tempfile::tempdir().unwrap();
        let log = |name: &str| folder.path().join(format!("0.744_Player_{name}_last.log"));
        let mark = |id: u64| {
            format!("[FLog::LogWin32BTId] LogWin32BTId, App, web launch, websiteBTId is {id}")
        };
        let started = SystemTime::now() - Duration::from_secs(1);
        write(&log("A"), &[mark(420), join(1)]);
        write(&log("B_CrashHandler"), &[mark(42)]);
        let mut follower = Follower::default();
        follower.update(folder.path(), started, 42, 7);
        assert!(follower.log.is_none());

        write(&log("C"), &[mark(42)]);
        follower.update(folder.path(), started, 42, 7);
        assert_eq!(follower.log, Some(log("C")));
        assert!(!follower.session.is_playing());

        write(&log("C"), &[join(1818)]);
        fs::File::options()
            .append(true)
            .open(log("C"))
            .unwrap()
            .write_all(b"2026 [FLog::Network] Sending disconnect with rea")
            .unwrap();
        follower.update(folder.path(), started, 42, 7);
        assert!(follower.session.is_playing());

        fs::File::options()
            .append(true)
            .open(log("C"))
            .unwrap()
            .write_all(b"son: 277\n")
            .unwrap();
        follower.update(folder.path(), started, 42, 7);
        assert!(!follower.session.is_playing());
    }

    #[test]
    fn a_log_from_before_the_client_started_is_not_its_own() {
        let folder = tempfile::tempdir().unwrap();
        let log = folder.path().join("0.744_Player_OLD_last.log");
        write(&log, &["userid:7,".to_owned()]);
        let later = SystemTime::now() + Duration::from_secs(60);
        assert_eq!(find(folder.path(), later, 42, 7), None);
        let created = fs::metadata(&log).unwrap().created().unwrap();
        assert_eq!(find(folder.path(), created, 42, 7), Some(log.clone()));
        let just_after = created + Duration::from_millis(16);
        assert_eq!(find(folder.path(), just_after, 42, 7), Some(log));
    }
}
