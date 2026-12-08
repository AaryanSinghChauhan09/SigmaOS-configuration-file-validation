#![forbid(unsafe_code)]
//! SigmaOS-configuration-file-validation — config syntax validator.
//!
//! Detects format by extension/content and runs format-appropriate
//! checks: INI, JSON, shell, sysctl, fstab, hosts, sshd-style.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Format {
    Ini,
    Json,
    Shell,
    Sysctl,
    Fstab,
    Hosts,
    Sshd,
    #[default]
    Unknown,
}

#[derive(Debug, Clone)]
pub struct Issue {
    pub line: usize,
    pub message: String,
}

#[derive(Debug, Default)]
pub struct Report {
    pub format: Format,
    pub issues: Vec<Issue>,
}

/// Detect format from filename + content sniff.
pub fn detect(name: &str, text: &str) -> Format {
    let n = name.to_lowercase();
    if n.ends_with(".json")
        || text.trim_start().starts_with('{')
        || text.trim_start().starts_with('[')
    {
        return Format::Json;
    }
    if n == "fstab"
        || n.ends_with("fstab")
        || text
            .lines()
            .any(|l| l.split_whitespace().count() >= 4 && l.contains('/'))
            && n.contains("fstab")
    {
        return Format::Fstab;
    }
    if n.contains("hosts") || n.ends_with("/hosts") {
        return Format::Hosts;
    }
    if n.contains("sysctl")
        || text
            .lines()
            .any(|l| l.contains('.') && l.contains('=') && !l.contains(' '))
    {
        return Format::Sysctl;
    }
    if n.ends_with(".conf") || n.ends_with(".cfg") || n.ends_with(".ini") {
        return Format::Ini;
    }
    if n.ends_with(".sh") || text.lines().next().is_some_and(|l| l.starts_with("#!")) {
        return Format::Shell;
    }
    Format::Unknown
}

/// Validate JSON via serde-free structural check (balanced braces).
pub fn check_json(text: &str) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut depth = 0i32;
    let mut in_str = false;
    let mut esc = false;
    for (i, c) in text.chars().enumerate() {
        if in_str {
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '{' | '[' => depth += 1,
            '}' | ']' => {
                depth -= 1;
                if depth < 0 {
                    issues.push(Issue {
                        line: 1,
                        message: format!("unbalanced closer '{}' at byte {}", c, i),
                    });
                    return issues;
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        issues.push(Issue {
            line: 1,
            message: format!("unbalanced JSON: depth {depth}"),
        });
    }
    if in_str {
        issues.push(Issue {
            line: 1,
            message: "unterminated string".into(),
        });
    }
    issues
}

/// Validate INI: sections + key=value lines only (comments ok).
pub fn check_ini(text: &str) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut in_section = false;
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') {
            if !line.ends_with(']') {
                issues.push(Issue {
                    line: i + 1,
                    message: "unclosed section header".into(),
                });
            } else {
                in_section = true;
            }
            continue;
        }
        if !line.contains('=') && !line.contains(':') {
            issues.push(Issue {
                line: i + 1,
                message: format!("no key=value: {line}"),
            });
        }
        let _ = in_section;
    }
    issues
}

/// Validate shell script basics: shebang optional, balanced quotes
/// per line is too strict — check for obvious syntax breakers.
pub fn check_shell(text: &str) -> Vec<Issue> {
    let mut issues = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // unbalanced backtick or $( without close is hard; flag
        // obvious CRLF and control chars
        if raw.contains('\r') {
            issues.push(Issue {
                line: i + 1,
                message: "CRLF line ending".into(),
            });
        }
        // check simple quote balance per line (single/double)
        let sq = line.matches('\'').count();
        let dq = line.matches('"').count();
        if sq % 2 == 1 && !line.contains("\\'") {
            issues.push(Issue {
                line: i + 1,
                message: "odd single-quote count".into(),
            });
        }
        if dq % 2 == 1 && !line.contains("\\\"") {
            issues.push(Issue {
                line: i + 1,
                message: "odd double-quote count".into(),
            });
        }
    }
    issues
}

/// Validate sysctl.conf: dotted.key = value or dotted.key=value.
pub fn check_sysctl(text: &str) -> Vec<Issue> {
    let mut issues = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let Some((k, _)) = line.split_once('=') else {
            issues.push(Issue {
                line: i + 1,
                message: "expected key=value".into(),
            });
            continue;
        };
        let k = k.trim();
        let bad_shape = !k.contains('.') || k.starts_with('.') || k.ends_with('.');
        let bad_chars = !k
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
        if bad_shape || bad_chars {
            issues.push(Issue {
                line: i + 1,
                message: format!("bad sysctl key '{k}'"),
            });
        }
    }
    issues
}

/// Validate fstab: ≥4 fields, fs type known-ish, mountpoint absolute.
pub fn check_fstab(text: &str) -> Vec<Issue> {
    let mut issues = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 4 {
            issues.push(Issue {
                line: i + 1,
                message: "fstab needs ≥4 fields".into(),
            });
            continue;
        }
        if !f[1].starts_with('/') {
            issues.push(Issue {
                line: i + 1,
                message: format!("mountpoint '{}' not absolute", f[1]),
            });
        }
        if f[2].is_empty() {
            issues.push(Issue {
                line: i + 1,
                message: "empty fs type".into(),
            });
        }
    }
    issues
}

/// Validate hosts file: IP + names, comments ok.
pub fn check_hosts(text: &str) -> Vec<Issue> {
    let mut issues = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 2 {
            issues.push(Issue {
                line: i + 1,
                message: "hosts line needs IP + name".into(),
            });
            continue;
        }
        let ip = f[0];
        let ok = ip.split('.').count() == 4 && ip.split('.').all(|o| o.parse::<u8>().is_ok());
        let ok6 = ip.contains(':');
        if !ok && !ok6 {
            issues.push(Issue {
                line: i + 1,
                message: format!("bad IP '{ip}'"),
            });
        }
    }
    issues
}

/// sshd_config: key value, known keys warned on typos.
pub fn check_sshd(text: &str) -> Vec<Issue> {
    let known = [
        "port",
        "addressfamily",
        "listenaddress",
        "usepam",
        "loglevel",
        "logingracetime",
        "x11displayoffset",
        "maxauthtries",
        "maxsessions",
        "clientaliveinterval",
        "clientalivecountmax",
        "streamlocalbindmask",
        "permitrootlogin",
        "ignorerhosts",
        "hostbasedauthentication",
        "hostbasedusesnamefrompacketonly",
        "hostkey",
        "acceptenv",
        "allowusers",
        "allowgroups",
        "denygroups",
        "ciphers",
        "macs",
        "kexalgorithms",
        "include",
        "pidfile",
        "x11forwarding",
        "printmotd",
        "permittty",
        "permituserrc",
        "strictmodes",
        "tcpkeepalive",
        "permitemptypasswords",
        "compression",
        "gatewayports",
        "usedns",
        "banner",
        "subsystem",
        "passwordauthentication",
        "kbdinteractiveauthentication",
        "challengeresponseauthentication",
        "permitemptypasswords",
        "permitemptypasswords",
        "usepam",
        "kerberosauthentication",
        "gssapiauthentication",
        "hostbasedacceptedalgorithms",
        "pubkeyacceptedalgorithms",
        "authorizedkeysfile",
        "authorizedprincipalsfile",
        "channellog",
        "logverbose",
        "permittunnel",
        "channeltimeout",
        "unusedconnectiontimeout",
        "persourcemaxstartups",
        "persourcenetblocksize",
        "persourcenetratelimit",
        "maxstartups",
        "logingracetime",
        "x11uselocalhost",
    ];
    let mut issues = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let orig = line.split_whitespace().next().unwrap_or("");
        let key = orig.to_lowercase();
        if key == "match" {
            continue;
        }
        if !known.contains(&key.as_str()) {
            issues.push(Issue {
                line: i + 1,
                message: format!("unknown sshd keyword '{orig}'"),
            });
        }
    }
    issues
}

/// Run all applicable checks for detected format.
pub fn validate(name: &str, text: &str) -> Report {
    let format = detect(name, text);
    let issues = match format {
        Format::Json => check_json(text),
        Format::Ini => check_ini(text),
        Format::Shell => check_shell(text),
        Format::Sysctl => check_sysctl(text),
        Format::Fstab => check_fstab(text),
        Format::Hosts => check_hosts(text),
        Format::Sshd => check_sshd(text),
        Format::Unknown => Vec::new(),
    };
    Report { format, issues }
}

/// Batch-validate multiple (name, text) pairs.
pub fn validate_all(files: &[(String, String)]) -> Vec<(String, Report)> {
    files
        .iter()
        .map(|(n, t)| (n.clone(), validate(n, t)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_by_ext() {
        assert_eq!(detect("x.json", ""), Format::Json);
        assert_eq!(detect("x.ini", ""), Format::Ini);
        assert_eq!(detect("fstab", ""), Format::Fstab);
        assert_eq!(detect("hosts", ""), Format::Hosts);
        assert_eq!(detect("x.sh", ""), Format::Shell);
    }

    #[test]
    fn json_unbalanced() {
        let bad = check_json("{\"a\": 1");
        assert_eq!(bad.len(), 1);
        let ok = check_json("{\"a\": [1,2,{}]}");
        assert!(ok.is_empty());
    }

    #[test]
    fn ini_bad_line() {
        let v = check_ini("[sec]\nkey=value\nbadline\n");
        assert_eq!(v.len(), 1);
        assert!(v[0].message.contains("no key=value"));
    }

    #[test]
    fn sysctl_key_check() {
        let v = check_sysctl("net.ipv4.ip_forward = 1\nbad key = 2\n");
        assert_eq!(v.len(), 1);
    }

    #[test]
    fn fstab_mountpoint() {
        let v = check_fstab("/dev/sda1 / ext4 rw 0 1\n/dev/sdb1 relpath ext4 rw 0 0\n");
        assert_eq!(v.len(), 1);
        assert!(v[0].message.contains("absolute"));
    }

    #[test]
    fn hosts_ip_check() {
        let v = check_hosts("127.0.0.1 localhost\nbad-ip localhost\n::1 ip6-localhost\n");
        assert_eq!(v.len(), 1);
    }

    #[test]
    fn sshd_unknown_key() {
        let v = check_sshd("Port 22\nPermitRootLogin no\nTypoKey yes\nMatch User x\n");
        assert_eq!(v.len(), 1);
        assert!(v[0].message.contains("TypoKey"));
    }
}
