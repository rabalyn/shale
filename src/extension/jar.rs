//! The session cookies of one run of a sink (EXT-135): the cookies a server sets in its answers (a session, as XWiki's form token needs one), kept
//! by the host for that run only and sent back to the account's own server only. A helper never sees one (`Set-Cookie` is not passed on, and no
//! request of the helper may carry a `Cookie` header), and the jar is not the stored cookie login: that one is the person's and is in the keyring.

use zeroize::Zeroizing;

/// The most cookies and the longest one a jar keeps; a server that sets more is not trusted with more.
const MAX_COOKIES: usize = 50;
const MAX_COOKIE: usize = 4096;

/// The cookies of one account in one run.
#[derive(Debug, Default)]
pub struct Jar {
    cookies: Vec<(String, String)>,
}

fn token(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c))
}

impl Jar {
    /// Takes the `Set-Cookie` lines of an answer of `host` (the account's own server, the caller has checked that). A cookie for another
    /// domain, one that is no `name=value`, one with a control character and a cookie that is over its limit are left out; an empty value or a
    /// `Max-Age` of 0 or less removes the cookie of that name.
    pub fn absorb(&mut self, lines: &[String], host: &str) {
        for line in lines {
            let mut parts = line.split(';');
            let Some((name, value)) = parts.next().and_then(|p| p.trim().split_once('=')) else { continue };
            let (name, value) = (name.trim(), value.trim());
            if !token(name) || line.len() > MAX_COOKIE || line.chars().any(char::is_control) || value.contains([' ', ',', '"']) {
                continue;
            }
            let mut gone = value.is_empty();
            let mut foreign = false;
            for attribute in parts {
                let Some((key, v)) = attribute.trim().split_once('=') else { continue };
                match key.trim().to_ascii_lowercase().as_str() {
                    "domain" => foreign |= !v.trim().trim_start_matches('.').eq_ignore_ascii_case(host),
                    "max-age" => gone |= v.trim().parse::<i64>().is_ok_and(|n| n <= 0),
                    _ => {}
                }
            }
            if foreign {
                continue;
            }
            self.cookies.retain(|(n, _)| n != name);
            if !gone && self.cookies.len() < MAX_COOKIES {
                self.cookies.push((name.to_string(), value.to_string()));
            }
        }
    }

    /// The value of a `Cookie` header, or none while the jar is empty.
    pub fn header(&self) -> Option<Zeroizing<String>> {
        (!self.cookies.is_empty()).then(|| Zeroizing::new(self.cookies.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join("; ")))
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.cookies.is_empty()
    }
}
