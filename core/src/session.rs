use url::Url;

/// Scoped, in-memory Netscape credentials. No logs or automatic credential discovery.
pub struct Session(Vec<Cookie>);
struct Cookie {
    domain: String,
    path: String,
    name: String,
    value: String,
    include_subdomains: bool,
    expires: u64,
}

impl Session {
    pub fn from_netscape(text: &str) -> Self {
        if text.len() > 1_000_000 {
            return Self(Vec::new());
        }
        Self(
            text.lines()
                .filter_map(|line| {
                    let line = line.strip_prefix("#HttpOnly_").unwrap_or(line);
                    if line.starts_with('#') || line.trim().is_empty() {
                        return None;
                    }
                    let row: Vec<_> = line.split('\t').collect();
                    if row.len() != 7 {
                        return None;
                    }
                    let domain = row[0].trim_start_matches('.').to_ascii_lowercase();
                    let subdomains = match row[1] {
                        "TRUE" => true,
                        "FALSE" => false,
                        _ => return None,
                    };
                    let path = row[2];
                    let name = row[5];
                    let value = row[6];
                    if !domain.contains('.')
                        || !domain
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
                        || !path.starts_with('/')
                        || !safe_cookie_name(name)
                        || !value
                            .bytes()
                            .all(|b| (0x21..=0x7e).contains(&b) && b != b';')
                        || !matches!(row[3], "TRUE" | "FALSE")
                    {
                        return None;
                    }
                    Some(Cookie {
                        domain,
                        path: path.into(),
                        name: name.into(),
                        value: value.into(),
                        include_subdomains: subdomains,
                        expires: row[4].parse().ok()?,
                    })
                })
                .take(3000)
                .collect(),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Requires an exact origin match to the link the user submitted, including port.
    /// Redirects never inherit authority to use the user's cookie file.
    pub fn header_for(&self, origin: &Url, target: &Url, now: u64) -> Option<String> {
        if target.scheme() != "https" || target.origin() != origin.origin() {
            return None;
        }
        let host = target.host_str()?;
        let mut matching: Vec<&Cookie> = self
            .0
            .iter()
            .filter(|c| {
                (c.expires == 0 || c.expires > now)
                    && (host == c.domain
                        || (c.include_subdomains
                            && host
                                .strip_suffix(&c.domain)
                                .is_some_and(|prefix| prefix.ends_with('.'))))
                    && path_matches(&c.path, target.path())
            })
            .collect();
        matching.sort_by_key(|c| std::cmp::Reverse(c.path.len()));
        let header = matching
            .into_iter()
            .map(|c| format!("{}={}", c.name, c.value))
            .collect::<Vec<_>>()
            .join("; ");
        (!header.is_empty() && header.len() <= 8192).then_some(header)
    }
}

fn safe_cookie_name(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

fn path_matches(scope: &str, path: &str) -> bool {
    path == scope
        || path
            .strip_prefix(scope)
            .is_some_and(|suffix| scope.ends_with('/') || suffix.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn host_path_expiry_and_redirect_scope() {
        let s = Session::from_netscape("# Netscape HTTP Cookie File\n#HttpOnly_.example.org\tTRUE\t/media\tTRUE\t0\tSID\tdemo\n.example.org\tTRUE\t/\tTRUE\t2\tOLD\tno");
        let parse = |v| Url::parse(v).unwrap();
        let origin = parse("https://cdn.example.org/watch");
        assert_eq!(
            s.header_for(&origin, &parse("https://cdn.example.org/media/a"), 3)
                .as_deref(),
            Some("SID=demo")
        );
        for denied in [
            "https://cdn.example.org/mediabox",
            "https://other.example.org/media",
            "https://cdn.example.org:444/media",
            "http://cdn.example.org/media",
            "https://cdn.evil.org/media",
        ] {
            assert!(s.header_for(&origin, &parse(denied), 3).is_none());
        }
    }
    #[test]
    fn rejects_header_injection() {
        assert!(Session::from_netscape(".example.org\tTRUE\t/\tTRUE\t0\tx\ta;b").is_empty());
    }
}
