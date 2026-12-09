//! FreeDOS domain model: `config.sys` / `autoexec.bat` parsing and
//! FAT12/16/32 boot-sector layout.
//!
//! Faithful to FreeDOS conventions: CONFIG.SYS holds kernel directives
//! (`DEVICE=`, `SHELL=`, `LASTDRIVE=`, `FILES=`, `BUFFERS=`, `FCBS=`,
//! `DOS=`, `SET` is not valid here); AUTOEXEC.BAT holds PATH, PROMPT,
//! and program invocations. Boot sectors carry the `EB 3C 90` jump,
//! OEM name, bytes/sector, sectors/cluster, reserved sectors, FAT
//! count, root entries, total sectors, media descriptor, FAT size,
//! sectors/track, heads, hidden sectors, total sectors (32-bit),
//! drive number, boot signature, volume ID, volume label, FS type.
#![forbid(unsafe_code)]
use std::collections::BTreeMap;

// ---------- config.sys ----------

/// A CONFIG.SYS directive.
#[derive(Debug, Clone, PartialEq)]
pub enum ConfigDirective {
    /// `DEVICE=<driver> [options]` — load a device driver.
    Device {
        driver: String,
        options: Vec<String>,
    },
    /// `DEVICEHIGH=` variant.
    DeviceHigh {
        driver: String,
        options: Vec<String>,
    },
    /// `SHELL=<path> [options]` — command interpreter.
    Shell { path: String, options: Vec<String> },
    /// `LASTDRIVE=<X>` — highest drive letter.
    LastDrive(char),
    /// `FILES=<n>` / `BUFFERS=<n>` / `FCBS=<n>` numeric knobs.
    Knob { name: &'static str, value: u32 },
    /// `DOS=<opts>` e.g. `DOS=HIGH,UMB`.
    Dos(Vec<String>),
    /// `REM`/`;` comment or empty.
    Comment,
    /// Unrecognized directive kept verbatim.
    Other(String),
}

/// Parse CONFIG.SYS text into directives. Lines may be continued with
/// `^` at end-of-line? FreeDOS doesn't support continuation; one
/// directive per line. Case-insensitive keywords.
pub fn parse_config_sys(text: &str) -> Vec<ConfigDirective> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|line| {
            let upper = line.to_ascii_uppercase();
            if upper.starts_with("REM") || upper.starts_with(';') {
                return ConfigDirective::Comment;
            }
            if let Some(rest) = upper.strip_prefix("DEVICEHIGH=") {
                return split_driver(rest, true);
            }
            if let Some(rest) = upper.strip_prefix("DEVICE=") {
                return split_driver(rest, false);
            }
            if let Some(rest) = upper.strip_prefix("SHELL=") {
                let (path, opts) = split_first(rest);
                return ConfigDirective::Shell {
                    path: path.to_string(),
                    options: opts.iter().map(|s| s.to_string()).collect(),
                };
            }
            if let Some(rest) = upper.strip_prefix("LASTDRIVE=") {
                if let Some(c) = rest.trim().chars().next() {
                    return ConfigDirective::LastDrive(c.to_ascii_uppercase());
                }
            }
            for (prefix, name) in [
                ("FILES=", "FILES"),
                ("BUFFERS=", "BUFFERS"),
                ("FCBS=", "FCBS"),
                ("STACKS=", "STACKS"),
            ] {
                if let Some(rest) = upper.strip_prefix(prefix) {
                    if let Ok(v) = rest.trim().parse::<u32>() {
                        return ConfigDirective::Knob { name, value: v };
                    }
                }
            }
            if let Some(rest) = upper.strip_prefix("DOS=") {
                return ConfigDirective::Dos(
                    rest.split(',').map(|s| s.trim().to_string()).collect(),
                );
            }
            ConfigDirective::Other(line.to_string())
        })
        .collect()
}

fn split_driver(rest: &str, high: bool) -> ConfigDirective {
    let (driver, opts) = split_first(rest);
    let opts: Vec<String> = opts.iter().map(|s| s.to_string()).collect();
    if high {
        ConfigDirective::DeviceHigh {
            driver: driver.to_string(),
            options: opts,
        }
    } else {
        ConfigDirective::Device {
            driver: driver.to_string(),
            options: opts,
        }
    }
}

/// Split "path arg1 arg2" into (first-token, rest-tokens). Quoted
/// first token supported.
fn split_first(s: &str) -> (&str, Vec<&str>) {
    let s = s.trim();
    if let Some(stripped) = s.strip_prefix('"') {
        if let Some(end) = stripped.find('"') {
            let path = &s[..end + 2];
            let rest = s[end + 2..].split_whitespace().collect();
            return (path, rest);
        }
    }
    let mut it = s.splitn(2, char::is_whitespace);
    let first = it.next().unwrap_or("");
    let rest = it
        .next()
        .map(|r| r.split_whitespace().collect())
        .unwrap_or_default();
    (first, rest)
}

// ---------- autoexec.bat ----------

/// An AUTOEXEC.BAT line.
#[derive(Debug, Clone, PartialEq)]
pub enum BatchLine {
    /// `@ECHO OFF`-style echo control.
    Echo(bool),
    /// `PATH=...` / `SET ...` / `PROMPT=...` assignments.
    Set { name: String, value: String },
    /// `REM` comment.
    Comment,
    /// Program invocation (command + args).
    Command { cmd: String, args: Vec<String> },
    /// `LH`/`LH ...` load-high prefix treated as command.
    Label(String),
}

/// Parse AUTOEXEC.BAT lines.
pub fn parse_autoexec(text: &str) -> Vec<BatchLine> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|line| {
            let upper = line.to_ascii_uppercase();
            if upper.starts_with("REM") {
                return BatchLine::Comment;
            }
            if upper.starts_with("@ECHO") {
                return BatchLine::Echo(upper.contains("ON") && !upper.contains("OFF"));
            }
            if upper.starts_with("ECHO ") {
                return BatchLine::Echo(true);
            }
            if upper.starts_with(':') {
                return BatchLine::Label(line[1..].trim().to_string());
            }
            // KEY=VALUE or SET KEY=VALUE
            let orig_body = line
                .strip_prefix("SET ")
                .or_else(|| line.strip_prefix("set "))
                .unwrap_or(line);
            if let Some(eq2) = orig_body.find('=') {
                return BatchLine::Set {
                    name: orig_body[..eq2].trim().to_string(),
                    value: orig_body[eq2 + 1..].trim().to_string(),
                };
            }
            // command
            let mut parts = line.split_whitespace();
            let cmd = parts.next().unwrap_or("").to_string();
            BatchLine::Command {
                cmd,
                args: parts.map(str::to_string).collect(),
            }
        })
        .collect()
}

/// Effective PATH entries from SET lines (last wins, like DOS).
pub fn effective_env(lines: &[BatchLine]) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    for l in lines {
        if let BatchLine::Set { name, value } = l {
            env.insert(name.to_ascii_uppercase(), value.clone());
        }
    }
    env
}

// ---------- FAT boot sector ----------

/// Filesystem variant detected from boot sector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FatKind {
    /// FAT12 (media F0/F8–FF, small).
    Fat12,
    /// FAT16.
    Fat16,
    /// FAT32.
    Fat32,
    /// ExFAT.
    ExFat,
    /// Unknown.
    Unknown,
}

/// Parsed boot sector (first 512 bytes of a FAT volume).
#[derive(Debug, Clone)]
pub struct BootSector {
    /// Jump instruction + NOP (EB 3C 90 typically).
    pub jump: [u8; 3],
    /// OEM name (8 bytes, e.g. "MSDOS5.0").
    pub oem: String,
    /// Bytes per sector (usually 512).
    pub bytes_per_sector: u16,
    /// Sectors per cluster.
    pub sectors_per_cluster: u8,
    /// Reserved sectors before first FAT.
    pub reserved_sectors: u16,
    /// Number of FATs.
    pub fats: u8,
    /// Max root dir entries (0 for FAT32).
    pub root_entries: u16,
    /// Total sectors (16-bit field; 0 if 32-bit used).
    pub total_sectors16: u16,
    /// Media descriptor byte.
    pub media: u8,
    /// Sectors per FAT (16-bit field).
    pub fat_size16: u16,
    /// Sectors per track.
    pub sectors_per_track: u16,
    /// Number of heads.
    pub heads: u16,
    /// Hidden sectors.
    pub hidden_sectors: u32,
    /// Total sectors (32-bit field).
    pub total_sectors32: u32,
    /// Drive number.
    pub drive: u8,
    /// Boot signature 0x55AA.
    pub signature: u16,
    /// Volume ID (FAT32 offset 0x43; FAT16 0x27).
    pub volume_id: Option<u32>,
    /// Volume label (11 bytes).
    pub label: Option<String>,
    /// FS type string ("FAT12   " etc.).
    pub fs_type: Option<String>,
    /// FAT32 extra: sectors per FAT (32-bit, offset 0x24).
    pub fat_size32: Option<u32>,
    /// FAT32 root cluster.
    pub root_cluster: Option<u16>,
    /// Detected filesystem kind.
    pub kind: FatKind,
}

fn le16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}
fn le32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

/// Parse a 512-byte boot sector.
pub fn parse_boot_sector(b: &[u8]) -> Result<BootSector, &'static str> {
    if b.len() < 512 {
        return Err("boot sector shorter than 512 bytes");
    }
    let sig = le16(b, 510);
    // FAT32/ExFAT keep the FS-type string at 0x52; FAT12/16 at 0x36.
    let fs_type32 = String::from_utf8_lossy(&b[82..90]).trim().to_string();
    let fs_type16 = String::from_utf8_lossy(&b[54..62]).trim().to_string();
    let fs_type_raw = if fs_type32 == "FAT32" || fs_type32 == "EXFAT" {
        fs_type32
    } else {
        fs_type16
    };
    let label16 = String::from_utf8_lossy(&b[43..54]).trim().to_string();
    let label32 = String::from_utf8_lossy(&b[71..82]).trim().to_string();
    let kind = match fs_type_raw.as_str() {
        "FAT32" => FatKind::Fat32,
        "FAT16" => FatKind::Fat16,
        "FAT12" => FatKind::Fat12,
        "EXFAT" => FatKind::ExFat,
        _ => {
            // heuristic: fat32 has root_entries==0 and fat_size16==0
            if le16(b, 17) == 0 && le16(b, 22) == 0 {
                FatKind::Fat32
            } else {
                FatKind::Unknown
            }
        }
    };
    let is32 = kind == FatKind::Fat32;
    let label_raw = if is32 { label32 } else { label16 };
    Ok(BootSector {
        jump: [b[0], b[1], b[2]],
        oem: String::from_utf8_lossy(&b[3..11])
            .trim_end_matches('\0')
            .to_string(),
        bytes_per_sector: le16(b, 11),
        sectors_per_cluster: b[13],
        reserved_sectors: le16(b, 14),
        fats: b[16],
        root_entries: le16(b, 17),
        total_sectors16: le16(b, 19),
        media: b[21],
        fat_size16: le16(b, 22),
        sectors_per_track: le16(b, 24),
        heads: le16(b, 26),
        hidden_sectors: le32(b, 28),
        total_sectors32: le32(b, 32),
        drive: b[36],
        signature: sig,
        volume_id: if is32 {
            Some(le32(b, 67))
        } else {
            Some(le32(b, 39))
        },
        label: if label_raw.is_empty() {
            None
        } else {
            Some(label_raw)
        },
        fs_type: if fs_type_raw.is_empty() {
            None
        } else {
            Some(fs_type_raw)
        },
        fat_size32: if is32 { Some(le32(b, 36)) } else { None },
        root_cluster: if is32 { Some(le16(b, 44)) } else { None },
        kind,
    })
}

/// Total sectors accounting for 16/32-bit fields.
pub fn total_sectors(bs: &BootSector) -> u32 {
    if bs.total_sectors32 != 0 {
        bs.total_sectors32
    } else {
        bs.total_sectors16 as u32
    }
}

/// Total bytes on volume.
pub fn volume_bytes(bs: &BootSector) -> u64 {
    total_sectors(bs) as u64 * bs.bytes_per_sector as u64
}

/// Root directory sector count (FAT12/16; FAT32 uses cluster chain).
pub fn root_dir_sectors(bs: &BootSector) -> u32 {
    if bs.kind == FatKind::Fat32 {
        0
    } else {
        (bs.root_entries as u32 * 32).div_ceil(bs.bytes_per_sector as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_sys_directives() {
        let text = "\
DEVICE=HIMEM.SYS
DEVICEHIGH=EMM386.EXE NOEMS
SHELL=\"C:\\\\DOS\\\\COMMAND.COM\" /E:512 /P
LASTDRIVE=Z
FILES=60
BUFFERS=30
DOS=HIGH,UMB
REM a comment
";
        let d = parse_config_sys(text);
        assert!(matches!(&d[0], ConfigDirective::Device { driver, .. } if driver == "HIMEM.SYS"));
        assert!(matches!(&d[1], ConfigDirective::DeviceHigh { .. }));
        assert!(
            matches!(&d[2], ConfigDirective::Shell { path, .. } if path.contains("COMMAND.COM"))
        );
        assert_eq!(d[3], ConfigDirective::LastDrive('Z'));
        assert_eq!(
            d[4],
            ConfigDirective::Knob {
                name: "FILES",
                value: 60
            }
        );
        assert_eq!(
            d[6],
            ConfigDirective::Dos(vec!["HIGH".into(), "UMB".into()])
        );
        assert_eq!(d[7], ConfigDirective::Comment);
    }

    #[test]
    fn autoexec_lines() {
        let text = "\
@ECHO OFF
SET PATH=C:\\DOS;C:\\GAMES
PROMPT=$P$G
LH MSCDEX.EXE /D:CD001
WIN
";
        let lines = parse_autoexec(text);
        assert_eq!(lines[0], BatchLine::Echo(false));
        assert!(matches!(&lines[1], BatchLine::Set { name, .. } if name == "PATH"));
        assert!(matches!(&lines[3], BatchLine::Command { cmd, .. } if cmd == "LH"));
        let env = effective_env(&lines);
        assert_eq!(env["PATH"], "C:\\DOS;C:\\GAMES");
        assert_eq!(env["PROMPT"], "$P$G");
    }

    fn fat16_boot() -> [u8; 512] {
        let mut b = [0u8; 512];
        b[0] = 0xEB;
        b[1] = 0x3C;
        b[2] = 0x90;
        b[3..11].copy_from_slice(b"MSDOS5.0");
        b[11..13].copy_from_slice(&512u16.to_le_bytes());
        b[13] = 8; // spc
        b[14..16].copy_from_slice(&1u16.to_le_bytes()); // reserved
        b[16] = 2; // fats
        b[17..19].copy_from_slice(&512u16.to_le_bytes()); // root entries
        b[19..21].copy_from_slice(&0u16.to_le_bytes()); // totsec16
        b[21] = 0xF8; // media
        b[22..24].copy_from_slice(&9u16.to_le_bytes()); // fat size
        b[24..26].copy_from_slice(&63u16.to_le_bytes());
        b[26..28].copy_from_slice(&255u16.to_le_bytes());
        b[32..36].copy_from_slice(&2048u32.to_le_bytes()); // totsec32
        b[36] = 0x80; // drive
        b[39..43].copy_from_slice(&0x12345678u32.to_le_bytes()); // vol id
        b[43..54].copy_from_slice(b"SIGMAOS    ");
        b[54..62].copy_from_slice(b"FAT16   ");
        b[510] = 0x55;
        b[511] = 0xAA;
        b
    }

    #[test]
    fn parses_fat16_boot() {
        let bs = parse_boot_sector(&fat16_boot()).unwrap();
        assert_eq!(bs.kind, FatKind::Fat16);
        assert_eq!(bs.bytes_per_sector, 512);
        assert_eq!(bs.media, 0xF8);
        assert_eq!(total_sectors(&bs), 2048);
        assert_eq!(volume_bytes(&bs), 2048 * 512);
        assert_eq!(bs.label.as_deref(), Some("SIGMAOS"));
        assert_eq!(bs.fs_type.as_deref(), Some("FAT16"));
        assert_eq!(bs.signature, 0xAA55);
        assert!(root_dir_sectors(&bs) > 0);
    }
}
