//! EXT-135: the session cookies of one run: kept, sent back, left out when they are for another domain, and gone with the jar.

use super::jar::Jar;

fn lines(l: &[&str]) -> Vec<String> {
    l.iter().map(|s| s.to_string()).collect()
}

// spec: EXT-135
#[test]
fn ext_135_the_jar_keeps_the_cookies_of_the_server_and_sends_them_as_one_header() {
    let mut jar = Jar::default();
    assert!(jar.is_empty() && jar.header().is_none());
    jar.absorb(&lines(&["JSESSIONID=abc; Path=/; HttpOnly", "theme=dark"]), "wiki.example.org");
    assert_eq!(jar.header().unwrap().as_str(), "JSESSIONID=abc; theme=dark");
    // a new value replaces the old one of the name; a Max-Age of 0 or an empty value removes it
    jar.absorb(&lines(&["JSESSIONID=def"]), "wiki.example.org");
    assert_eq!(jar.header().unwrap().as_str(), "theme=dark; JSESSIONID=def");
    jar.absorb(&lines(&["theme=; Max-Age=0"]), "wiki.example.org");
    assert_eq!(jar.header().unwrap().as_str(), "JSESSIONID=def");
    jar.absorb(&lines(&["JSESSIONID=x; Max-Age=-1"]), "wiki.example.org");
    assert!(jar.is_empty());
}

// spec: EXT-135
#[test]
fn ext_135_a_cookie_for_another_domain_or_a_bad_one_is_left_out() {
    let mut jar = Jar::default();
    jar.absorb(&lines(&["a=1; Domain=evil.example", "b=2; Domain=.wiki.example.org", "c d=3", "e", "f=4\u{7}", "g=has space", "=h", "ok=5"]), "wiki.example.org");
    assert_eq!(jar.header().unwrap().as_str(), "b=2; ok=5");
    // no more than 50 of them, none over 4 KB
    let many: Vec<String> = (0..80).map(|i| format!("n{i}=v")).collect();
    let mut jar = Jar::default();
    jar.absorb(&many, "h");
    assert_eq!(jar.header().unwrap().split("; ").count(), 50);
    let mut jar = Jar::default();
    jar.absorb(&[format!("big={}", "x".repeat(5000))], "h");
    assert!(jar.is_empty());
}
