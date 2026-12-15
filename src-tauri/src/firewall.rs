//! Windows Firewall check for the phone companion.
//!
//! When Windows' "Allow access?" prompt for the suite is cancelled or closed, Windows adds inbound
//! BLOCK rules for rfam-suite.exe. A block rule beats every allow rule, so phones can't connect even
//! after a port rule is added. This finds those rules and, with the user's UAC approval, disables
//! them (they are kept, not deleted) and adds an inbound allow rule for the suite program.
#![cfg_attr(not(windows), allow(dead_code))]

use serde::Serialize;

#[derive(Serialize, Clone, Default)]
pub struct Firewall {
    /// False on macOS/Linux: nothing to check.
    pub applies: bool,
    /// Enabled inbound block rules that name this program.
    pub blocking: Vec<String>,
    /// The check itself failed (for example PowerShell missing); the message.
    pub error: Option<String>,
}

pub const ALLOW_RULE: &str = "RFAM Suite (phone companion)";

/// PowerShell that finds the enabled inbound block rules for `$exe` (paths in rules can be
/// lower-cased or carry %VARS%, so compare expanded and case-insensitive).
fn find_script(exe: &str) -> String {
    format!(
        "$exe = '{}'\n\
         Get-NetFirewallApplicationFilter | Where-Object {{ [Environment]::ExpandEnvironmentVariables($_.Program) -ieq $exe }} | \
         Get-NetFirewallRule | Where-Object {{ $_.Enabled -eq 'True' -and $_.Direction -eq 'Inbound' -and $_.Action -eq 'Block' }}",
        exe.replace('\'', "''")
    )
}

/// What the elevated PowerShell runs: disable the block rules and add one allow rule for the program.
pub fn fix_script(exe: &str) -> String {
    format!(
        "{} | Disable-NetFirewallRule\n\
         if (-not (Get-NetFirewallRule -DisplayName '{ALLOW_RULE}' -ErrorAction SilentlyContinue)) {{\n\
           New-NetFirewallRule -DisplayName '{ALLOW_RULE}' -Direction Inbound -Program $exe -Action Allow -Profile Any | Out-Null\n\
         }}",
        find_script(exe)
    )
}

/// `-EncodedCommand` takes base64 of UTF-16LE. Unlike a script file, it isn't subject to the
/// execution policy that managed lab PCs often set.
pub fn encode_command(script: &str) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(windows)]
fn powershell(args: &[&str]) -> Result<std::process::Output, String> {
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive"]).args(args);
    crate::install::hide_console(&mut cmd);
    cmd.output()
        .map_err(|e| format!("couldn't run PowerShell: {e}"))
}

#[cfg(windows)]
fn exe() -> Result<String, String> {
    std::env::current_exe()
        .map(|p| p.display().to_string())
        .map_err(|e| e.to_string())
}

#[cfg(windows)]
pub fn check() -> Firewall {
    let run = || -> Result<Vec<String>, String> {
        let script = format!(
            "{} | ForEach-Object {{ $_.DisplayName }}",
            find_script(&exe()?)
        );
        let out = powershell(&["-EncodedCommand", &encode_command(&script)])?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect())
    };
    match run() {
        Ok(blocking) => Firewall {
            applies: true,
            blocking,
            error: None,
        },
        Err(e) => Firewall {
            applies: true,
            blocking: vec![],
            error: Some(e),
        },
    }
}

#[cfg(not(windows))]
pub fn check() -> Firewall {
    Firewall::default()
}

/// Runs the fix elevated: Windows shows a UAC prompt. Then checks again.
#[cfg(windows)]
pub fn fix() -> Result<Firewall, String> {
    let inner = encode_command(&fix_script(&exe()?));
    let outer = format!(
        "$p = Start-Process powershell.exe -Verb RunAs -Wait -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile','-NonInteractive','-EncodedCommand','{inner}'; exit $p.ExitCode"
    );
    let out = powershell(&["-EncodedCommand", &encode_command(&outer)])?;
    if !out.status.success() {
        let e = String::from_utf8_lossy(&out.stderr);
        if e.contains("canceled") || e.contains("cancelled") {
            return Err("Windows didn't get administrator approval, so nothing changed.".into());
        }
        return Err(format!("the firewall change failed: {}", e.trim()));
    }
    Ok(check())
}

#[cfg(not(windows))]
pub fn fix() -> Result<Firewall, String> {
    Ok(Firewall::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoded_command_is_utf16le_base64() {
        // PowerShell docs example: "dir" -> ZABpAHIA
        assert_eq!(encode_command("dir"), "ZABpAHIA");
        assert_eq!(encode_command("a"), "YQA=");
    }

    #[test]
    fn scripts_quote_the_path_and_only_touch_inbound_blocks() {
        let s = fix_script(r"C:\Users\o'brien\AppData\Local\RFAM Suite\rfam-suite.exe");
        assert!(s.contains(r"$exe = 'C:\Users\o''brien\AppData\Local\RFAM Suite\rfam-suite.exe'"));
        assert!(s.contains("$_.Action -eq 'Block'") && s.contains("$_.Direction -eq 'Inbound'"));
        assert!(s.contains("Disable-NetFirewallRule") && !s.contains("Remove-NetFirewallRule"));
        assert!(s.contains("-Program $exe -Action Allow -Profile Any"));
    }

    /// Runs the real query on Windows CI: the script must parse and run (no block rules there).
    #[cfg(windows)]
    #[test]
    fn check_runs_on_windows() {
        let fw = check();
        assert!(fw.applies);
        assert_eq!(fw.error, None);
        assert!(fw.blocking.is_empty(), "{:?}", fw.blocking);
    }
}
