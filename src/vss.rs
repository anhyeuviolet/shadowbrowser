//! Finding volumes and their snapshots.
//!
//! Uses the WMI class `Win32_ShadowCopy` rather than the text printed by `vssadmin`: its
//! dates carry a time zone and do not depend on the language of Windows.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use windows::Win32::Storage::FileSystem::{
    GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW, GetVolumeNameForVolumeMountPointW,
    GetVolumePathNamesForVolumeNameW,
};
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::Win32::UI::Shell::IsUserAnAdmin;
use windows::core::PCWSTR;
use wmi::{WMIConnection, WMIDateTime, WMIError};

use crate::timefmt::{self, FileTime};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub id: String,
    /// Folder that acts as the root of the snapshot. Ends with a separator.
    pub root: PathBuf,
    pub created: FileTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    /// `\\?\Volume{guid}\`, or any other unique text in tests.
    pub id: String,
    pub label: String,
    /// Where the live volume is mounted, such as `C:\`. Empty when it has no drive letter.
    pub mounts: Vec<PathBuf>,
    /// Newest first.
    pub snapshots: Vec<Snapshot>,
}

impl Volume {
    pub fn title(&self) -> String {
        let place = match self.mounts.first() {
            Some(m) => m.display().to_string().trim_end_matches('\\').to_owned(),
            None => {
                let id = self.id.trim_start_matches(r"\\?\Volume").trim_end_matches('\\');
                id.chars().take(10).collect::<String>() + "…"
            }
        };
        if self.label.is_empty() { place } else { format!("{place}  {}", self.label) }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListError {
    NeedsAdmin,
    Other(String),
}

/// Where the snapshot list comes from. Tests supply their own.
pub type Provider = std::sync::Arc<dyn Fn() -> Result<Vec<Volume>, ListError> + Send + Sync>;

/// The Windows folder, asked from Windows itself. Environment variables and the search path
/// can be changed by a normal user, and this program runs as administrator.
pub fn windows_dir() -> PathBuf {
    let mut buf = [0u16; 260];
    // SAFETY: the buffer is passed with its length.
    let n = unsafe { GetSystemWindowsDirectoryW(Some(&mut buf)) } as usize;
    if n == 0 || n >= buf.len() {
        return PathBuf::from(r"C:\Windows");
    }
    PathBuf::from(String::from_utf16_lossy(&buf[..n]))
}

pub fn is_admin() -> bool {
    // SAFETY: no arguments, no preconditions.
    unsafe { IsUserAnAdmin() }.as_bool()
}

#[derive(Deserialize)]
#[serde(rename = "Win32_ShadowCopy", rename_all = "PascalCase")]
struct ShadowRow {
    #[serde(rename = "ID")]
    id: String,
    device_object: String,
    volume_name: String,
    install_date: Option<WMIDateTime>,
}

fn wmi_error(e: &WMIError) -> ListError {
    if is_admin() { ListError::Other(e.to_string()) } else { ListError::NeedsAdmin }
}

/// Lists local fixed volumes and every snapshot on this computer. Takes a few hundred
/// milliseconds, so call it from a background thread.
pub fn list() -> Result<Vec<Volume>, ListError> {
    let con = WMIConnection::new().map_err(|e| wmi_error(&e))?;
    let rows: Vec<ShadowRow> = con.query().map_err(|e| wmi_error(&e))?;
    let mut volumes = fixed_volumes();
    for r in rows {
        let snap = Snapshot {
            id: r.id,
            root: device_root(&r.device_object),
            created: r.install_date.map_or(0, |d| timefmt::from_utc(d.0.to_utc())),
        };
        match volumes.iter_mut().find(|v| v.id.eq_ignore_ascii_case(&r.volume_name)) {
            Some(v) => v.snapshots.push(snap),
            None => {
                let mut v = describe(&r.volume_name);
                v.snapshots.push(snap);
                volumes.push(v);
            }
        }
    }
    for v in &mut volumes {
        v.snapshots.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| a.id.cmp(&b.id)));
    }
    Ok(volumes)
}

fn device_root(device: &str) -> PathBuf {
    PathBuf::from(format!("{}\\", device.trim_end_matches('\\')))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn from_wide(b: &[u16]) -> String {
    let n = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    String::from_utf16_lossy(&b[..n])
}

fn fixed_volumes() -> Vec<Volume> {
    const DRIVE_FIXED: u32 = 3;
    // SAFETY: no arguments.
    let mask = unsafe { GetLogicalDrives() };
    let mut out: Vec<Volume> = Vec::new();
    for i in 0..26u8 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let w = wide(&format!("{}:\\", (b'A' + i) as char));
        // SAFETY: `w` is NUL terminated.
        if unsafe { GetDriveTypeW(PCWSTR(w.as_ptr())) } != DRIVE_FIXED {
            continue;
        }
        let mut buf = [0u16; 64];
        // SAFETY: `w` is NUL terminated and the buffer length is passed by the slice.
        // Fails for drives made with `subst`, which are not volumes.
        if unsafe { GetVolumeNameForVolumeMountPointW(PCWSTR(w.as_ptr()), &mut buf) }.is_err() {
            continue;
        }
        let id = from_wide(&buf);
        if !out.iter().any(|v| v.id == id) {
            out.push(describe(&id));
        }
    }
    out
}

fn describe(volume: &str) -> Volume {
    let w = wide(volume);
    let mut names = vec![0u16; 4096];
    let mut len = 0;
    // SAFETY: `w` is NUL terminated and `names` is passed with its length.
    let ok = unsafe {
        GetVolumePathNamesForVolumeNameW(PCWSTR(w.as_ptr()), Some(&mut names), &raw mut len)
    }
    .is_ok();
    let mounts = if ok {
        names
            .split(|c| *c == 0)
            .take_while(|s| !s.is_empty())
            .map(|s| PathBuf::from(String::from_utf16_lossy(s)))
            .collect()
    } else {
        Vec::new()
    };
    let mut label = [0u16; 261];
    // SAFETY: as above.
    let _ = unsafe {
        GetVolumeInformationW(PCWSTR(w.as_ptr()), Some(&mut label), None, None, None, None)
    };
    Volume { id: volume.to_owned(), label: from_wide(&label), mounts, snapshots: Vec::new() }
}

// ---------------------------------------------------------------- used by --self-test only

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct CreateIn {
    volume: String,
    context: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct CreateOut {
    return_value: u32,
    #[serde(rename = "ShadowID")]
    shadow_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename = "Win32_ShadowCopy")]
struct ShadowClass {}

pub fn create(volume: &str) -> Result<String, String> {
    let con = WMIConnection::new().map_err(|e| e.to_string())?;
    let out: CreateOut = con
        .exec_class_method::<ShadowClass, _>(
            "Create",
            CreateIn { volume: volume.into(), context: "ClientAccessible".into() },
        )
        .map_err(|e| e.to_string())?;
    match out.shadow_id {
        Some(id) if out.return_value == 0 => Ok(id),
        _ => Err(format!("Win32_ShadowCopy.Create returned {}", out.return_value)),
    }
}

/// Deletes one snapshot. Only ever called with an id that `create` returned.
pub fn delete(id: &str) -> Result<(), String> {
    let con = WMIConnection::new().map_err(|e| e.to_string())?;
    con.delete_instance(&format!("Win32_ShadowCopy.ID=\"{id}\"")).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_root_ends_with_one_separator() {
        let r = r"\\?\GLOBALROOT\Device\HarddiskVolumeShadowCopy7";
        assert_eq!(device_root(r).as_os_str(), &*format!(r"{r}\"));
        assert_eq!(device_root(&format!(r"{r}\")).as_os_str(), &*format!(r"{r}\"));
        // Joining keeps the device name intact.
        assert_eq!(device_root(r).join("Users").as_os_str(), &*format!(r"{r}\Users"));
    }

    #[test]
    fn windows_folder_is_real() {
        assert!(windows_dir().join(r"System32\ntdll.dll").exists());
        assert!(windows_dir().join("explorer.exe").exists());
    }

    #[test]
    fn lists_local_volumes() {
        let v = fixed_volumes();
        assert!(v.iter().any(|v| !v.mounts.is_empty()), "{v:?}");
        assert!(v.iter().all(|v| v.id.starts_with(r"\\?\Volume{")));
    }

    #[test]
    fn without_admin_the_error_says_so() {
        if !is_admin() {
            assert_eq!(list().unwrap_err(), ListError::NeedsAdmin);
        }
    }
}
