use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{Result, Write};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use windows::Win32::System::SystemInformation::GetLocalTime;

const MOST_LINES: usize = 1000;
const LONGEST_LINE: usize = 400;
const LARGEST_FILE: u64 = 2 * 1024 * 1024;
const FILE: &str = "log.txt";
const OLD_FILE: &str = "log-old.txt";

static JOURNAL: Mutex<Journal> = Mutex::new(Journal::new());

#[derive(Serialize)]
pub struct News {
    total: usize,
    lines: Vec<String>,
}

struct Journal {
    lines: VecDeque<String>,
    total: usize,
    file: Option<File>,
}

impl Journal {
    const fn new() -> Self {
        Self {
            lines: VecDeque::new(),
            total: 0,
            file: None,
        }
    }

    fn add(&mut self, text: &str) {
        let now = unsafe { GetLocalTime() };
        let text: String = text
            .chars()
            .take(LONGEST_LINE)
            .map(|it| if it.is_control() { ' ' } else { it })
            .collect();
        let line = format!(
            "{:02}:{:02}:{:02}  {text}",
            now.wHour, now.wMinute, now.wSecond
        );
        if let Some(file) = &mut self.file {
            let day = format!("{:04}-{:02}-{:02}", now.wYear, now.wMonth, now.wDay);
            let _ = writeln!(file, "{day} {line}");
        }
        if self.lines.len() == MOST_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
        self.total += 1;
    }

    fn since(&self, total: usize) -> News {
        let new = self.total.saturating_sub(total).min(self.lines.len());
        let known = self.lines.len() - new;
        News {
            total: self.total,
            lines: self.lines.iter().skip(known).cloned().collect(),
        }
    }

    fn write_to(&mut self, folder: &Path) -> Result<()> {
        let path = folder.join(FILE);
        if fs::metadata(&path).is_ok_and(|it| it.len() > LARGEST_FILE) {
            fs::rename(&path, folder.join(OLD_FILE))?;
        }
        self.file = Some(File::options().create(true).append(true).open(path)?);
        Ok(())
    }
}

fn journal() -> MutexGuard<'static, Journal> {
    JOURNAL.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn note(text: impl AsRef<str>) {
    journal().add(text.as_ref());
}

pub fn detail(text: impl FnOnce() -> String) {
    let mut journal = journal();
    if journal.file.is_some() {
        journal.add(&text());
    }
}

pub fn since(total: usize) -> News {
    journal().since(total)
}

pub fn all() -> String {
    let lines = journal().since(0).lines;
    lines.join("\r\n")
}

pub fn debug(folder: Option<&Path>) {
    let mut journal = journal();
    let Some(folder) = folder else {
        if journal.file.is_some() {
            journal.add("Debug mode off");
        }
        journal.file = None;
        return;
    };
    match journal.write_to(folder) {
        Ok(()) => journal.add("Debug mode on"),
        Err(error) => journal.add(&format!("The log can't be written: {error}")),
    }
}

// people post logs in public, so an account is never named in one
pub fn who(user_id: u64) -> String {
    format!("Account ..{:04}", user_id % 10_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hands_out_only_what_is_new_and_forgets_the_oldest() {
        let mut journal = Journal::new();
        for count in 0..MOST_LINES + 5 {
            journal.add(&format!("line {count}"));
        }
        let all = journal.since(0);
        assert_eq!((all.total, all.lines.len()), (MOST_LINES + 5, MOST_LINES));
        assert!(all.lines[0].ends_with("line 5"));
        assert!(journal.since(all.total).lines.is_empty());
        journal.add("two\r\nlines");
        assert!(journal.since(all.total).lines[0].ends_with("two  lines"));
    }

    #[test]
    fn writes_to_a_file_only_when_asked() {
        let folder = tempfile::tempdir().unwrap();
        let mut journal = Journal::new();
        journal.add("before");
        assert!(!folder.path().join(FILE).exists());
        journal.write_to(folder.path()).unwrap();
        journal.add("after");
        let text = fs::read_to_string(folder.path().join(FILE)).unwrap();
        assert!(text.ends_with("after\n") && !text.contains("before"));
    }

    #[test]
    fn an_account_is_not_named() {
        assert_eq!(who(1234567890), "Account ..7890");
        assert_eq!(who(1), "Account ..0001");
    }
}
