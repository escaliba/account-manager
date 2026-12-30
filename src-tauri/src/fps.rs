use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

const OPEN: &str = "<int name=\"FramerateCap\">";
const CLOSE: &str = "</int>";

pub fn apply(folder: &Path, cap: u16) -> Result<()> {
    let path = newest(folder)?;
    let text = fs::read_to_string(&path)?;
    let next = with_cap(&text, cap)
        .ok_or_else(|| Error::new(ErrorKind::InvalidData, "no FramerateCap setting"))?;
    if next == text {
        return Ok(());
    }
    let permissions = fs::metadata(&path)?.permissions();
    if permissions.readonly() {
        let mut writable = permissions.clone();
        #[allow(clippy::permissions_set_readonly_false)]
        writable.set_readonly(false);
        fs::set_permissions(&path, writable)?;
    }
    let staged = path.with_extension("tmp");
    let written = fs::write(&staged, next).and_then(|()| fs::rename(&staged, &path));
    if permissions.readonly() {
        fs::set_permissions(&path, permissions)?;
    }
    written
}

fn newest(folder: &Path) -> Result<PathBuf> {
    let version = |path: &Path| -> Option<u32> {
        path.file_name()?
            .to_str()?
            .strip_prefix("GlobalBasicSettings_")?
            .strip_suffix(".xml")?
            .parse()
            .ok()
    };
    fs::read_dir(folder)?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter_map(|path| Some((version(&path)?, path)))
        .max()
        .map(|(_, path)| path)
        .ok_or_else(|| Error::new(ErrorKind::NotFound, "open Roblox once first"))
}

fn with_cap(text: &str, cap: u16) -> Option<String> {
    let start = text.find(OPEN)? + OPEN.len();
    let end = start + text[start..].find(CLOSE)?;
    Some(format!("{}{cap}{}", &text[..start], &text[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = "<roblox>\r\n<int name=\"Other\">1</int>\r\n<int name=\"FramerateCap\">240</int>\r\n<int name=\"Last\">2</int>\r\n</roblox>";

    #[test]
    fn changes_only_the_cap_in_the_players_newest_file() {
        let folder = tempfile::tempdir().unwrap();
        let file = |name: &str| folder.path().join(name);
        for name in [
            "GlobalBasicSettings_9.xml",
            "GlobalBasicSettings_13.xml",
            "GlobalBasicSettings_13_Studio.xml",
        ] {
            fs::write(file(name), BODY).unwrap();
        }
        apply(folder.path(), 60).unwrap();
        assert_eq!(
            fs::read_to_string(file("GlobalBasicSettings_13.xml")).unwrap(),
            BODY.replace("240", "60")
        );
        for name in [
            "GlobalBasicSettings_9.xml",
            "GlobalBasicSettings_13_Studio.xml",
        ] {
            assert_eq!(fs::read_to_string(file(name)).unwrap(), BODY);
        }
    }

    #[test]
    fn keeps_a_read_only_file_read_only() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("GlobalBasicSettings_13.xml");
        fs::write(&path, BODY).unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions.clone()).unwrap();
        apply(folder.path(), 144).unwrap();
        assert!(fs::metadata(&path).unwrap().permissions().readonly());
        assert!(fs::read_to_string(&path).unwrap().contains(">144<"));
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(&path, permissions).unwrap();
    }

    #[test]
    fn leaves_an_unfamiliar_file_alone() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("GlobalBasicSettings_13.xml");
        fs::write(&path, "<roblox></roblox>").unwrap();
        assert!(apply(folder.path(), 60).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "<roblox></roblox>");
        assert!(apply(tempfile::tempdir().unwrap().path(), 60).is_err());
    }
}
