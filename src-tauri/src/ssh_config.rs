//! Liest Geräte aus ~/.ssh/config. Unterstützt Host, HostName, User, Port und IdentityFile.
//! Include- und Match-Blöcke werden noch nicht ausgewertet.

#[derive(Debug, PartialEq)]
pub struct Found {
    pub name: String,
    pub host: String,
    pub user: String,
    pub port: u16,
    /// Schlüsseldateien, die für diesen Computer eingetragen sind.
    pub identities: Vec<String>,
}

#[derive(Default)]
struct Block {
    patterns: Vec<String>,
    host: Option<String>,
    user: Option<String>,
    port: Option<u16>,
    identities: Vec<String>,
}

pub fn read_default() -> Vec<Found> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    let me = std::env::var(if cfg!(windows) { "USERNAME" } else { "USER" }).unwrap_or_default();
    home.and_then(|h| std::fs::read_to_string(std::path::Path::new(&h).join(".ssh/config")).ok())
        .map(|text| parse(&text, &me))
        .unwrap_or_default()
}

pub fn parse(text: &str, default_user: &str) -> Vec<Found> {
    // Einträge vor dem ersten Host gelten für alle.
    let mut blocks = vec![Block { patterns: vec!["*".into()], ..Default::default() }];
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once(|c: char| c.is_whitespace() || c == '=') else {
            continue;
        };
        let value = value.trim_start_matches(|c: char| c.is_whitespace() || c == '=').trim();
        let clean = value.trim_matches('"').to_string();
        let block = blocks.last_mut().unwrap();
        match key.to_lowercase().as_str() {
            "host" => blocks.push(Block {
                patterns: value.split_whitespace().map(|p| p.trim_matches('"').into()).collect(),
                ..Default::default()
            }),
            "match" => blocks.push(Block::default()),
            // Bei SSH gilt immer der erste gefundene Wert.
            "hostname" => block.host = block.host.take().or(Some(clean)),
            "user" => block.user = block.user.take().or(Some(clean)),
            "identityfile" => block.identities.push(clean),
            "port" => block.port = block.port.or(clean.parse().ok()),
            _ => {}
        }
    }

    let mut found: Vec<Found> = vec![];
    for name in blocks.iter().flat_map(|b| &b.patterns) {
        if name.contains(['*', '?', '!']) || found.iter().any(|f| &f.name == name) {
            continue;
        }
        let hits: Vec<_> = blocks.iter().filter(|b| applies(&b.patterns, name)).collect();
        let host = hits.iter().find_map(|b| b.host.clone()).unwrap_or_else(|| name.clone());
        let user = hits.iter().find_map(|b| b.user.clone()).unwrap_or_else(|| default_user.into());
        // «git» ist das Konto von Diensten wie GitHub, kein eigener Computer.
        if user == "git" {
            continue;
        }
        found.push(Found {
            name: name.clone(),
            host: host.replace("%h", name),
            user,
            port: hits.iter().find_map(|b| b.port).unwrap_or(22),
            identities: hits.iter().flat_map(|b| b.identities.clone()).collect(),
        });
    }
    found
}

fn applies(patterns: &[String], name: &str) -> bool {
    let excluded = patterns.iter().any(|p| p.strip_prefix('!').is_some_and(|p| glob(p, name)));
    !excluded && patterns.iter().any(|p| glob(p, name))
}

fn glob(pattern: &str, text: &str) -> bool {
    let mut p = pattern.chars();
    match p.next() {
        None => text.is_empty(),
        Some('*') => {
            glob(p.as_str(), text)
                || text.chars().next().is_some_and(|c| glob(pattern, &text[c.len_utf8()..]))
        }
        Some(c) => text
            .chars()
            .next()
            .is_some_and(|t| (c == '?' || c == t) && glob(p.as_str(), &text[t.len_utf8()..])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_devices_and_defaults() {
        let text = "# Kommentar\nHost server\n  HostName 192.168.1.10\n  User max\n  IdentityFile ~/.ssh/heim\n\nHost pc laptop\n  HostName=%h.local\n  Port 2222\n\nHost github.com\n  User git\n\nHost * !pc\n  User alle\n";
        let f = parse(text, "ich");
        let d = |n: &str, h: &str, u: &str, port| Found { name: n.into(), host: h.into(), user: u.into(), port, identities: vec![] };
        assert_eq!(
            f,
            vec![
                Found { identities: vec!["~/.ssh/heim".into()], ..d("server", "192.168.1.10", "max", 22) },
                d("pc", "pc.local", "ich", 2222),
                d("laptop", "laptop.local", "alle", 2222),
            ]
        );
    }

    #[test]
    fn empty_file() {
        assert!(parse("", "ich").is_empty());
    }
}
