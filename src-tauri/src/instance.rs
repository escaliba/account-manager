use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::{Duration, SystemTime};

use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, FILETIME, GetLastError, HANDLE, UNICODE_STRING,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    CreateMutexW, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
};
use windows::core::{HSTRING, Owned};

const LOCKS: [&str; 2] = ["ROBLOX_singletonMutex", "ROBLOX_singletonEvent"];
const PLAYER: &str = "RobloxPlayerBeta.exe";
const CLOSING_TIME_MS: u32 = 5000;
const FROM_1601_TO_1970: Duration = Duration::from_secs(11_644_473_600);

#[derive(Clone)]
pub struct Client {
    pub process_id: u32,
    pub tracker_id: u64,
    pub started: SystemTime,
}

pub struct Locks(Sender<(bool, Sender<bool>)>);

impl Locks {
    pub fn new() -> Self {
        Self::with_names(LOCKS.map(String::from))
    }

    fn with_names(names: [String; 2]) -> Self {
        let (requests, inbox) = channel::<(bool, Sender<bool>)>();
        // Windows abandons a mutex when its owning thread ends, so one thread keeps both
        thread::spawn(move || {
            let mut held: [Option<Owned<HANDLE>>; 2] = [None, None];
            for (wanted, reply) in inbox {
                for (slot, name) in held.iter_mut().zip(&names) {
                    if !wanted {
                        *slot = None;
                    } else if slot.is_none() {
                        *slot = claim(name);
                    }
                }
                let _ = reply.send(held.iter().all(Option::is_some));
            }
        });
        Self(requests)
    }

    pub fn set(&self, wanted: bool) -> bool {
        let (reply, answer) = channel();
        self.0.send((wanted, reply)).is_ok() && answer.recv().unwrap_or(false)
    }
}

fn claim(name: &str) -> Option<Owned<HANDLE>> {
    unsafe {
        let handle = CreateMutexW(None, true, &HSTRING::from(name));
        let existed = GetLastError() == ERROR_ALREADY_EXISTS;
        let handle = Owned::new(handle.ok()?);
        (!existed).then_some(handle)
    }
}

pub fn clients() -> Vec<Client> {
    clients_named(PLAYER)
}

fn clients_named(name: &str) -> Vec<Client> {
    running(name)
        .into_iter()
        .filter_map(|process_id| {
            Some(Client {
                process_id,
                tracker_id: tracker_of(&command_line(process_id)?)?,
                started: started(process_id)?,
            })
        })
        .collect()
}

pub fn close(wanted: impl Fn(&Client) -> bool) -> Vec<u32> {
    close_named(PLAYER, wanted)
}

fn close_named(name: &str, wanted: impl Fn(&Client) -> bool) -> Vec<u32> {
    let mut clients = clients_named(name);
    clients.retain(|client| wanted(client) && end(client.process_id).is_ok());
    clients.iter().map(|client| client.process_id).collect()
}

fn tracker_of(command_line: &str) -> Option<u64> {
    command_line
        .split('+')
        .find_map(|part| part.strip_prefix("browsertrackerid:"))?
        .trim_end_matches('"')
        .parse()
        .ok()
}

fn started(process_id: u32) -> Option<SystemTime> {
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    unsafe {
        let access = PROCESS_QUERY_LIMITED_INFORMATION;
        let process = Owned::new(OpenProcess(access, false, process_id).ok()?);
        GetProcessTimes(*process, created, exited, kernel, user).ok()?;
    }
    let ticks = u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime);
    let since_1601 = Duration::from_micros(ticks / 10);
    Some(SystemTime::UNIX_EPOCH + since_1601.checked_sub(FROM_1601_TO_1970)?)
}

fn end(process_id: u32) -> windows::core::Result<()> {
    unsafe {
        let access = PROCESS_TERMINATE | PROCESS_SYNCHRONIZE;
        let process = Owned::new(OpenProcess(access, false, process_id)?);
        TerminateProcess(*process, 0)?;
        WaitForSingleObject(*process, CLOSING_TIME_MS);
    }
    Ok(())
}

fn command_line(process_id: u32) -> Option<String> {
    unsafe {
        let access = PROCESS_QUERY_LIMITED_INFORMATION;
        let process = Owned::new(OpenProcess(access, false, process_id).ok()?);
        let mut answer = vec![0u64; 8192];
        let status = NtQueryInformationProcess(
            *process,
            ProcessCommandLineInformation,
            answer.as_mut_ptr().cast(),
            size_of_val(answer.as_slice()) as u32,
            &mut 0,
        );
        if status.is_err() {
            return None;
        }
        let text = &*answer.as_ptr().cast::<UNICODE_STRING>();
        let units = std::slice::from_raw_parts(text.Buffer.0, usize::from(text.Length) / 2);
        Some(String::from_utf16_lossy(units))
    }
}

fn running(name: &str) -> Vec<u32> {
    let mut found_ids = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found_ids;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = Process32FirstW(snapshot, &mut entry).is_ok();
        while found {
            let end = entry.szExeFile.iter().position(|&unit| unit == 0);
            let exe = String::from_utf16_lossy(&entry.szExeFile[..end.unwrap_or(0)]);
            if exe.eq_ignore_ascii_case(name) {
                found_ids.push(entry.th32ProcessID);
            }
            found = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    found_ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};
    use windows::Win32::System::Threading::CreateEventW;

    fn names(tag: &str) -> [String; 2] {
        LOCKS.map(|lock| format!("{lock}_test_{tag}_{}", std::process::id()))
    }

    #[test]
    fn holds_both_names_and_blocks_an_event_of_the_same_name() {
        let names = names("free");
        let locks = Locks::with_names(names.clone());
        assert!(locks.set(true));
        assert!(locks.set(true));
        assert!(claim(&names[0]).is_none());
        unsafe {
            assert!(CreateEventW(None, true, false, &HSTRING::from(names[1].as_str())).is_err());
        }
    }

    #[test]
    fn retries_after_roblox_lets_go() {
        let names = names("busy");
        let event = unsafe {
            Owned::new(CreateEventW(None, true, false, &HSTRING::from(names[1].as_str())).unwrap())
        };
        let locks = Locks::with_names(names);
        assert!(!locks.set(true));
        drop(event);
        assert!(locks.set(true));
    }

    #[test]
    fn lets_go_when_multi_is_turned_off() {
        let names = names("off");
        let locks = Locks::with_names(names.clone());
        assert!(locks.set(true));
        assert!(!locks.set(false));
        assert!(claim(&names[0]).is_some());
        assert!(locks.set(true));
    }

    #[test]
    fn counts_running_processes() {
        let own = std::env::current_exe().unwrap();
        let ids = running(own.file_name().unwrap().to_str().unwrap());
        assert!(ids.contains(&std::process::id()));
        assert!(running("no-such-program.exe").is_empty());
    }

    #[test]
    fn closes_only_the_client_of_the_same_account() {
        let (wanted, other) = (100_000_000_000 + u64::from(std::process::id()), 7);
        let mut clients = [wanted, other].map(|tracker_id| {
            Command::new("cmd.exe")
                .args([
                    "/k",
                    &format!("rem +browsertrackerid:{tracker_id}+channel:"),
                ])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()
                .unwrap()
        });
        let age = clients_named("cmd.exe")
            .iter()
            .find(|client| client.tracker_id == wanted)
            .map(|client| client.started.elapsed().unwrap_or_default());
        assert!(
            age.is_some_and(|age| age < Duration::from_secs(20)),
            "{age:?}"
        );
        assert_eq!(
            close_named("cmd.exe", |it| it.tracker_id == wanted).len(),
            1
        );
        assert!(clients[0].wait().is_ok());
        assert!(clients[1].try_wait().unwrap().is_none());
        assert_eq!(
            close_named("cmd.exe", |it| it.tracker_id == wanted).len(),
            0
        );
        clients[1].kill().unwrap();
        clients[1].wait().unwrap();
    }

    #[test]
    fn reads_the_account_out_of_a_launch_command() {
        let command = r#""C:\RobloxPlayerBeta.exe" roblox-player:1+launchmode:play+browsertrackerid:827400321351+robloxLocale:en_us"#;
        assert_eq!(tracker_of(command), Some(827400321351));
        let last = r#""C:\RobloxPlayerBeta.exe" roblox-player:1+browsertrackerid:42""#;
        assert_eq!(tracker_of(last), Some(42));
        assert_eq!(tracker_of("RobloxPlayerBeta.exe --app"), None);
    }

    #[test]
    #[ignore = "looks at the running Roblox"]
    fn live_command_lines_of_roblox_are_readable() {
        for id in running(PLAYER) {
            let text = command_line(id).expect("readable");
            println!("tracker visible: {}", text.contains("+browsertrackerid:"));
        }
    }
}
