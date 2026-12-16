//! From a post to a note: `fetch_saved` gets the whole self-thread and every picture / video
//! (background job, blocking), `post_note` writes the Markdown (pure, no network), `post_title`
//! names the note, `marker` / `note_has_post` spot a second import of the same post.
//!
//! How the pieces fit with the vault (see `import.rs` for e-mails): the caller saves each
//! `SavedPost::media` file with `media::save_bytes(vault, &m.file_name, &m.data, date)`, collects the
//! returned paths in the same order, and passes them to `post_note`.

use super::*;
use crate::html_markdown::{md_link, md_url, plain_text};
use crate::import::{front, header_item, list, local_stamp, safe_title, yaml};
use crate::media;
use crate::time as t;
use std::path::{Path, PathBuf};

/// One downloaded media file.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedMedia {
    /// the name to save it under (with extension)
    pub file_name: String,
    pub data: Vec<u8>,
    /// which post of `SavedPost::thread` it belongs to, and which of that post's `media`
    pub post: usize,
    pub item: usize,
}

/// A media file that could not be downloaded (too big, gone, error): the note links to its address.
#[derive(Clone, Debug, PartialEq)]
pub struct FailedMedia {
    pub url: String,
    pub error: String,
    pub post: usize,
    pub item: usize,
}

/// Everything needed to write the note, fetched in one go.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedPost {
    /// the self-thread in reading order (just the post when it is not a thread)
    pub thread: Vec<Post>,
    /// who boosted / reposted the post in the feed
    pub reposted_by: Option<Author>,
    pub media: Vec<SavedMedia>,
    pub failed_media: Vec<FailedMedia>,
    /// why only the one post was saved, when the thread could not be fetched
    pub thread_error: Option<String>,
    /// replies of other people below the thread (their media is not downloaded, only linked);
    /// they go into the note only when they are still here (the Import dialog can drop them)
    pub replies: Vec<Reply>,
    /// the id of the post that starts the conversation the first post replies to, as the network
    /// gives it (SOC-070); `None` when the post starts it or the network did not say
    pub root: Option<String>,
}

/// Fetch the self-thread of `post` and download all media of all its posts (blocking: use a
/// background thread). Problems with single files or the thread are not fatal, see the fields.
/// `stop` is asked before the thread and before each file: when it says yes, nothing is returned (JOB-036).
pub fn fetch_saved(client: &mut Client, post: &Post, stop: &dyn Fn() -> bool) -> Option<SavedPost> {
    if stop() {
        return None;
    }
    let (mut thread, thread_error, replies, root) = match client.thread_with_replies(post) {
        Ok((t, r, root)) if t.iter().any(|p| p.id == post.id) => (t, None, r, root),
        Ok(_) => (vec![post.clone()], None, vec![], None),
        Err(e) => (vec![post.clone()], Some(e), vec![], None),
    };
    // the post as the feed showed it (same content; keeps the card and counters the user saw)
    if thread.len() == 1 {
        thread[0] = Post { reposted_by: None, ..post.clone() };
    }
    let mut saved = SavedPost { thread, reposted_by: post.reposted_by.clone(), media: vec![], failed_media: vec![], thread_error, replies, root };
    let mut n = 0;
    for (pi, p) in saved.thread.clone().iter().enumerate() {
        for (mi, m) in p.media.iter().enumerate() {
            if stop() {
                return None;
            }
            n += 1;
            match client.download_media(p, m) {
                Ok((data, content_type)) => saved.media.push(SavedMedia { file_name: media_file_name(p, m, n, content_type.as_deref(), &data), data, post: pi, item: mi }),
                Err(error) => saved.failed_media.push(FailedMedia { url: m.url.clone(), error, post: pi, item: mi }),
            }
        }
    }
    Some(saved)
}

/// The extensions a saved post medium may have: pictures, sound and video. The name a server sends is
/// not trusted for anything else (`.exe`, `.html`), and a file that is a program inside is `.bin`
/// whatever it is called (SEC-036).
const MEDIA_EXTS: [&str; 17] = ["png", "jpg", "jpeg", "webp", "gif", "bmp", "mp4", "m4v", "webm", "mov", "mkv", "mp3", "m4a", "ogg", "opus", "wav", "flac"];

/// "ada_m.test-1.jpg": author and running number, the extension from the address or the content type
/// when it is one of [`MEDIA_EXTS`], else from the first bytes of a picture, else `bin`.
fn media_file_name(p: &Post, m: &Media, n: usize, content_type: Option<&str>, data: &[u8]) -> String {
    let stem: String = p.author.handle.chars().map(|c| if c.is_alphanumeric() || matches!(c, '-' | '.') { c } else { '_' }).collect();
    let ext = Path::new(&m.file_name_hint)
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty() && e.len() <= 5 && e.chars().all(|c| c.is_ascii_alphanumeric()))
        .map(|e| e.to_ascii_lowercase())
        .filter(|e| MEDIA_EXTS.contains(&e.as_str()))
        .or_else(|| {
            content_type.and_then(|c| {
                match c {
                    "image/jpeg" => "jpg",
                    "image/png" => "png",
                    "image/webp" => "webp",
                    "image/gif" => "gif",
                    "video/mp4" => "mp4",
                    "video/webm" => "webm",
                    "audio/mpeg" => "mp3",
                    "audio/ogg" => "ogg",
                    _ => return None,
                }
                .to_string()
                .into()
            })
        });
    let ext = ext.or_else(|| crate::image_cache::sniff(data).map(String::from));
    // a program inside is never given a name that says picture or video
    let is_program = matches!(crate::opener::judge_attachment("x.png", data), crate::opener::Opening::Refused(_));
    format!("{}-{n}.{}", stem.trim_matches('.'), if is_program { "bin".into() } else { ext.unwrap_or_else(|| "bin".into()) })
}

/// The date of a post in the local time zone (today when the post has no date).
fn local_day(at: i64) -> (i32, u32, u32) {
    if at == 0 {
        media::local_date()
    } else {
        t::civil_from_days(t::utc_to_local(at).0)
    }
}

/// "2024-05-17 @ada.bsky.social – first words of the post": the note's name, safe for file names.
pub fn post_title(p: &Post) -> String {
    let (y, m, d) = local_day(p.created_at);
    let plain = plain_text(&p.text_markdown);
    let mut words = String::new();
    for w in plain.split_whitespace() {
        if words.chars().count() + w.chars().count() > 60 || words.split(' ').count() >= 9 {
            break;
        }
        if !words.is_empty() {
            words.push(' ');
        }
        words.push_str(w);
    }
    let words = if words.is_empty() { plain.chars().take(40).collect() } else { words };
    let words = if words.trim().is_empty() {
        if p.media.is_empty() {
            "(post)".to_string()
        } else {
            "(media)".to_string()
        }
    } else {
        words
    };
    let raw = format!("{y:04}-{m:02}-{d:02} @{} – {}", p.author.handle, words);
    let cleaned: String = raw.chars().map(|c| if matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { ' ' } else { c }).filter(|c| !c.is_control()).collect();
    safe_title(&cleaned).trim_end_matches(['.', ' ']).to_string()
}

/// The front matter line that marks a note as made from this post (to spot a second import).
pub fn marker(post_id: &str) -> String {
    format!("post-id: {}", yaml(&crate::remote_text::neutralise(&crate::remote_text::plain_name(post_id))))
}

/// Whether a note's text says it was made from this post (as the first post of its thread, or
/// as any other post of the thread): look at its front matter, and only there (a line of a stranger's text is no identity).
pub fn note_has_post(note_text: &str, post_id: &str) -> bool {
    let m = marker(post_id);
    let quoted = yaml(&crate::remote_text::neutralise(&crate::remote_text::plain_name(post_id)));
    crate::import::own_text::front_lines(note_text).any(|l| {
        let l = l.trim();
        l == m || (l.starts_with("thread-ids:") && l.contains(&quoted))
    })
}

fn kind_word(k: MediaKind) -> &'static str {
    match k {
        MediaKind::Image => "image",
        MediaKind::Video => "video",
        MediaKind::Gifv => "animation",
        MediaKind::Audio => "audio",
        MediaKind::Other => "media",
    }
}

/// `[image](address)`, or just the address if it cannot be a Markdown link.
fn plain_link(label: &str, url: &str) -> String {
    match md_url(url) {
        Some(u) => format!("[{label}]({u})"),
        None => label.to_string(),
    }
}

fn quote_lines(s: &str) -> String {
    s.lines().map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") }).collect::<Vec<_>>().join("\n")
}

/// The Markdown of one post of a note (without its header).
fn post_body(saved: &SavedPost, pi: usize, rel: &[PathBuf]) -> String {
    let p = &saved.thread[pi];
    let mut blocks: Vec<String> = vec![];
    if let Some(cw) = &p.content_warning {
        blocks.push(quote_lines(&format!("CW: {cw}")));
    }
    if !p.text_markdown.trim().is_empty() {
        blocks.push(p.text_markdown.trim().to_string());
    }
    for (mi, m) in p.media.iter().enumerate() {
        let mut line = match saved.media.iter().position(|s| s.post == pi && s.item == mi).and_then(|k| rel.get(k)) {
            Some(path) => media::link_for(path),
            None => plain_link(kind_word(m.kind), &m.url),
        };
        if !m.alt.trim().is_empty() {
            line.push_str(&format!("\n*{}*", m.alt.trim().replace('\n', " ").replace('*', "\\*")));
        }
        blocks.push(line);
    }
    if let Some(q) = &p.quote {
        let mut inner = vec![format!("**Quote:** {} · {}", md_link(&format!("{} (@{})", q.author.name(), q.author.handle), &q.author.profile_url), plain_link("original", &q.url))];
        if let Some(cw) = &q.content_warning {
            inner.push(format!("CW: {cw}"));
        }
        if !q.text_markdown.trim().is_empty() {
            inner.push(q.text_markdown.trim().to_string());
        }
        for m in &q.media {
            inner.push(if m.alt.trim().is_empty() { plain_link(kind_word(m.kind), &m.url) } else { format!("{} — {}", plain_link(kind_word(m.kind), &m.url), m.alt.trim().replace('\n', " ")) });
        }
        blocks.push(quote_lines(&inner.join("\n")));
    }
    if let Some(c) = &p.link_card {
        let title = if c.title.trim().is_empty() { c.url.as_str() } else { c.title.trim() };
        let d = c.description.trim().replace('\n', " ");
        blocks.push(format!("{}{}", md_link(title, &c.url), if d.is_empty() { String::new() } else { format!(" — {d}") }));
    }
    blocks.join("\n\n")
}

/// "## Replies": each reply as a header line and its text inside nested block quotes (one level
/// per depth, at most 4); pictures and videos are only linked. Empty without replies.
fn replies_section(saved: &SavedPost) -> String {
    if saved.replies.is_empty() {
        return String::new();
    }
    let mut s = "\n## Replies\n".to_string();
    for r in &saved.replies {
        let p = &r.post;
        let mut head = vec![format!("**{}**", md_link(&format!("{} (@{})", p.author.name(), p.author.handle), &p.author.profile_url))];
        if p.created_at != 0 {
            head.push(local_stamp(p.created_at, false));
        }
        if !p.url.is_empty() {
            head.push(md_link("link", &p.url));
        }
        let mut lines = vec![head.join(" · "), String::new()];
        if let Some(cw) = &p.content_warning {
            lines.push(format!("CW: {cw}"));
            lines.push(String::new());
        }
        if !p.text_markdown.trim().is_empty() {
            lines.extend(p.text_markdown.trim().lines().map(String::from));
        }
        for m in &p.media {
            lines.push(if m.alt.trim().is_empty() { plain_link(kind_word(m.kind), &m.url) } else { format!("{} — {}", plain_link(kind_word(m.kind), &m.url), m.alt.trim().replace('\n', " ")) });
        }
        let prefix = ">".repeat(r.depth.min(3) + 1);
        s.push('\n');
        for l in lines {
            s.push_str(&if l.is_empty() { format!("{prefix}\n") } else { format!("{prefix} {l}\n") });
        }
    }
    s
}

/// The ids of a saved post (its first post) for the matching and the chain of its thread
/// (SOC-071, SOC-072, ADR-0032): the post id and the post it replies to, the root of the
/// conversation (in `references`, so `Ident::thread_id` is the root), the network and the time.
pub fn post_ident(saved: &SavedPost) -> crate::thread::Ident {
    let first = &saved.thread[0];
    let id = crate::thread::bare_id(&first.id);
    let root = saved.root.as_deref().map(crate::thread::bare_id).filter(|r| !r.is_empty() && *r != id);
    crate::thread::Ident {
        id,
        in_reply_to: first.reply_to.as_deref().map(crate::thread::bare_id).unwrap_or_default(),
        references: root.into_iter().collect(),
        network: first.network.key().into(),
        date_key: crate::thread::date_key(&if first.created_at == 0 { String::new() } else { local_stamp(first.created_at, false) }),
    }
}

/// A copy of the post with every text of other people made inert: link and embed syntax and `file:`
/// addresses escaped (`remote_text::neutralise`), names, handles, ids and addresses on one line
/// without invisible or direction characters (SEC-057). Only web and mail addresses are ever linked
/// (`md_url`); any other address stays text.
fn inert(saved: &SavedPost) -> SavedPost {
    use crate::remote_text::{neutralise, plain_name};
    let one_line = |s: &str| neutralise(&plain_name(s));
    let author = |a: &Author| Author { id: one_line(&a.id), handle: one_line(&a.handle), display_name: one_line(&a.display_name), profile_url: one_line(&a.profile_url), avatar_url: one_line(&a.avatar_url) };
    let media = |m: &Media| Media { alt: neutralise(&m.alt), ..m.clone() };
    let post = |p: &Post| Post {
        id: one_line(&p.id),
        url: one_line(&p.url),
        reply_to: p.reply_to.as_deref().map(one_line),
        author: author(&p.author),
        text_markdown: neutralise(&p.text_markdown),
        content_warning: p.content_warning.as_deref().map(neutralise),
        media: p.media.iter().map(media).collect(),
        quote: p.quote.as_ref().map(|q| {
            let mut q = q.clone();
            q.author = author(&q.author);
            q.id = one_line(&q.id);
            q.url = one_line(&q.url);
            q.text_markdown = neutralise(&q.text_markdown);
            q.content_warning = q.content_warning.as_deref().map(neutralise);
            q.media = q.media.iter().map(media).collect();
            q
        }),
        link_card: p.link_card.as_ref().map(|c| {
            let mut c = c.clone();
            c.title = neutralise(&c.title);
            c.description = neutralise(&c.description);
            c
        }),
        ..p.clone()
    };
    SavedPost { thread: saved.thread.iter().map(post).collect(), reposted_by: saved.reposted_by.as_ref().map(author), replies: saved.replies.iter().map(|r| Reply { post: post(&r.post), ..r.clone() }).collect(), ..saved.clone() }
}

/// The note for a saved post or thread. `media_rel_paths`: where each of `saved.media` was saved
/// in the vault (same order). `tags` and `people_links` (e.g. `[[Ada Lovelace]]`) as for e-mails.
/// The properties are the one record of the header (IMP-050, IMP-058); `header_list` also writes
/// them as a list below the title (IMP-052). `chain`: the `previous` / `next` links of the post's
/// thread (SOC-072).
pub fn post_note(saved: &SavedPost, media_rel_paths: &[PathBuf], tags: &[String], people_links: &[String], header_list: bool, chain: &crate::import::Chain) -> String {
    // the text of strangers is made inert before anything is written (SEC-041)
    let inert = inert(saved);
    let saved = &inert;
    let first = &saved.thread[0];
    let n = saved.thread.len();
    let when = |p: &Post| if p.created_at == 0 { String::new() } else { local_stamp(p.created_at, false) };
    let name = first.author.name();
    let mut s = front(
        &[
            ("type", "social-post".into()),
            ("source", "social".into()),
            ("network", first.network.key().into()),
            ("author", yaml(&format!("@{}", first.author.handle))),
            ("author-name", if first.author.display_name.trim().is_empty() { String::new() } else { yaml(&first.author.display_name) }),
            ("author-url", if first.author.profile_url.is_empty() { String::new() } else { yaml(&first.author.profile_url) }),
            ("date", when(first)),
            ("url", yaml(&first.url)),
            ("post-id", yaml(&first.id)),
            ("in-reply-to", first.reply_to.as_deref().filter(|r| !r.is_empty()).map(yaml).unwrap_or_default()),
            ("thread-id", Some(post_ident(saved).thread_id()).filter(|t| !t.is_empty()).map(|t| yaml(&t)).unwrap_or_default()),
            ("previous", chain.previous.as_deref().map(yaml).unwrap_or_default()),
            ("next", chain.next.as_deref().map(yaml).unwrap_or_default()),
            ("thread", if n > 1 { n.to_string() } else { String::new() }),
            ("replies", if saved.replies.is_empty() { String::new() } else { saved.replies.len().to_string() }),
            ("thread-ids", if n > 1 { format!("[{}]", saved.thread.iter().map(|p| yaml(&p.id)).collect::<Vec<_>>().join(", ")) } else { String::new() }),
            ("reposted-by", saved.reposted_by.as_ref().map(|b| yaml(&format!("{} (@{})", b.name(), b.handle))).unwrap_or_default()),
            ("people", list(people_links)),
        ],
        tags,
    );
    s.push_str(&format!("\n# {}\n\n", post_title(first)));
    if header_list {
        s.push_str(&header_item("Author", &md_link(&format!("{name} (@{})", first.author.handle), &first.author.profile_url)));
        if first.created_at != 0 {
            s.push_str(&header_item("Posted", &when(first)));
        }
        s.push_str(&header_item("Source", &if first.url.is_empty() { String::new() } else { md_link(&first.url, &first.url) }));
        if n > 1 {
            s.push_str(&header_item("Thread", &format!("{n} posts by @{}", first.author.handle)));
        }
        if let Some(b) = &saved.reposted_by {
            s.push_str(&header_item(if first.network == Network::Mastodon { "Boosted by" } else { "Reposted by" }, &md_link(&format!("{} (@{})", b.name(), b.handle), &b.profile_url)));
        }
        if !people_links.is_empty() {
            s.push_str(&header_item("People", &people_links.join(", ")));
        }
        s.push('\n');
    }
    if n == 1 {
        s.push_str("## Post\n\n");
        s.push_str(&post_body(saved, 0, media_rel_paths));
        s.push('\n');
    } else {
        s.push_str("## Thread\n");
        for (i, p) in saved.thread.iter().enumerate() {
            if i > 0 {
                s.push_str("\n---\n");
            }
            let mut head = vec![format!("**{}/{n}**", i + 1)];
            if p.created_at != 0 {
                head.push(when(p));
            }
            if !p.url.is_empty() {
                head.push(md_link("link", &p.url));
            }
            s.push_str(&format!("\n{}\n\n{}\n", head.join(" · "), post_body(saved, i, media_rel_paths)));
        }
    }
    s.push_str(&replies_section(saved));
    if !saved.failed_media.is_empty() || saved.thread_error.is_some() {
        // the note says what is missing instead of silently lacking it
        s.push_str("\n> [!warning] Not everything could be saved\n");
        if let Some(e) = &saved.thread_error {
            s.push_str(&format!("> Only this post was saved, the rest of the thread could not be fetched ({}).\n", e.replace('\n', " ")));
        }
        if !saved.failed_media.is_empty() {
            s.push_str("> Pictures or videos that could not be downloaded are linked to their address on the server.\n");
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::super::tests::post;
    use super::*;

    fn saved_of(thread: Vec<Post>) -> SavedPost {
        SavedPost { thread, reposted_by: None, media: vec![], failed_media: vec![], thread_error: None, replies: vec![], root: None }
    }

    fn media(kind: MediaKind, url: &str, alt: &str) -> Media {
        Media { kind, url: url.into(), preview_url: String::new(), alt: alt.into(), file_name_hint: file_name_from_url(url, "x.jpg"), blob_cid: None }
    }

    #[test]
    fn titles_are_short_and_safe() {
        let mut p = post("1", "ada", 1_715_941_800, None);
        p.author.handle = "ada@m.test".into();
        p.text_markdown = "Hello [@bob](https://m.test/@bob), see https://example.com/x: a/b \"quoted\" #1? and many more words to cut here and there".into();
        let t = post_title(&p);
        assert!(t.starts_with("20") && t.contains(" @ada@m.test – Hello @bob, see a b quoted 1 and"), "{t}");
        assert!(!t.contains(['/', ':', '"', '?', '#', '[']) || t.contains("@ada@m.test"), "{t}");
        assert!(!t.contains('/') && !t.contains('"') && !t.contains('?') && !t.contains('['), "{t}");
        assert!(t.chars().count() < 110, "{t}");
        p.text_markdown = String::new();
        assert!(post_title(&p).ends_with("– (post)"));
        p.media.push(media(MediaKind::Image, "https://f.test/a.png", ""));
        assert!(post_title(&p).ends_with("– (media)"));
        p.text_markdown = "Grüße 😀 aus Köln".into();
        assert!(post_title(&p).ends_with("– Grüße 😀 aus Köln"));
    }

    // spec: SOC-011
    // spec: IMP-050, IMP-052, IMP-058
    #[test]
    fn the_header_is_properties_and_a_list_only_on_request() {
        let mut p = post("42", "ada", 1_715_941_800, None);
        p.author.display_name = "Ada L.".into();
        let mut saved = saved_of(vec![p, post("43", "ada", 1_715_941_900, Some("42"))]);
        saved.reposted_by = Some(Author { handle: "cy@m.test".into(), display_name: "Cy".into(), profile_url: "https://m.test/@cy".into(), ..Default::default() });
        let people = ["[[Ada]]".to_string(), "[[Bob, Jr.]]".to_string()];
        let off = post_note(&saved, &[], &["social".into()], &people, false, &Default::default());
        for line in ["author-url: \"https://m.test/@ada\"\n", "reposted-by: \"Cy (@cy@m.test)\"\n", "people:\n  - \"[[Ada]]\"\n  - \"[[Bob, Jr.]]\"\n", "thread: 2\n", "url: \"https://m.test/@ada/42\"\n"] {
            assert!(off.contains(line), "missing {line:?} in\n{off}");
        }
        assert!(!off.contains("- **"), "no header list: {off}");
        let (head, body) = off.split_once("\n# ").unwrap();
        assert!(head.starts_with("---\n") && body.contains(" @ada@m.test – ") && body.contains("\n\n## Thread\n\n**1/2**"), "title, then the text directly: {off}");
        assert!(note_has_post(&off, "43"), "the marker is still found");
        let on = post_note(&saved, &[], &["social".into()], &people, true, &Default::default());
        assert!(on.contains("\n\n- **Author:** [Ada L. (@ada@m.test)](https://m.test/@ada)\n- **Posted:** "), "{on}");
        assert!(on.contains("- **Thread:** 2 posts by @ada@m.test\n- **Boosted by:** [Cy (@cy@m.test)](https://m.test/@cy)\n- **People:** [[Ada]], [[Bob, Jr.]]\n\n## Thread\n"), "{on}");
        // the list is the only difference in the text
        let strip = |t: &str| t.lines().filter(|l| !l.starts_with("- **")).collect::<Vec<_>>().join("\n").replace("\n\n\n", "\n\n");
        assert_eq!(strip(&on), strip(&off));
    }

    // spec: SOC-011
    #[test]
    fn single_post_note() {
        let mut p = post("42", "ada", 1_715_941_800, None);
        p.author.handle = "ada@m.test".into();
        p.author.display_name = "Ada \"Countess\" L.".into();
        p.content_warning = Some("food".into());
        p.text_markdown = "Lunch [#yum](https://m.test/tags/yum)\n\nsecond paragraph".into();
        p.media = vec![media(MediaKind::Image, "https://f.test/a.png", "a bowl of soup"), media(MediaKind::Video, "https://f.test/v.mp4", ""), media(MediaKind::Image, "https://f.test/gone.jpg", "")];
        p.link_card = Some(LinkCard { url: "https://example.com/r".into(), title: "Recipe".into(), description: "Soup".into() });
        let mut q = post("7", "bob", 1_715_900_000, None);
        q.text_markdown = "orig\n\nmore".into();
        q.media = vec![media(MediaKind::Image, "https://f.test/q.png", "q alt")];
        p.quote = Some(Box::new(q));
        let mut saved = saved_of(vec![p]);
        saved.reposted_by = Some(Author { handle: "cy@m.test".into(), display_name: "Cy".into(), profile_url: "https://m.test/@cy".into(), ..Default::default() });
        saved.media = vec![SavedMedia { file_name: "a.png".into(), data: vec![1], post: 0, item: 0 }, SavedMedia { file_name: "v.mp4".into(), data: vec![2], post: 0, item: 1 }];
        saved.failed_media = vec![FailedMedia { url: "https://f.test/gone.jpg".into(), error: "404".into(), post: 0, item: 2 }];
        let paths = vec![PathBuf::from("z_media/2024/05/240517_ada-1.png"), PathBuf::from("z_media/2024/05/240517_ada-2.mp4")];
        let n = post_note(&saved, &paths, &["social".into(), "recipes".into()], &["[[Ada]]".into()], true, &Default::default());
        let (y, m, d) = local_day(1_715_941_800);
        let stamp = local_stamp(1_715_941_800, false);
        assert!(n.starts_with("---\ntype: social-post\nsource: social\nnetwork: mastodon\nauthor: \"@ada@m.test\"\nauthor-name: \"Ada \\\"Countess\\\" L.\"\n"), "{n}");
        for line in
            [format!("date: {stamp}"), "url: \"https://m.test/@ada/42\"".into(), "post-id: \"42\"".into(), "tags: [social, recipes]".into(), format!("# {y:04}-{m:02}-{d:02} @ada@m.test – Lunch #yum second paragraph").replace("#yum", "yum")]
        {
            let l = line.trim_start_matches("# ");
            assert!(n.contains(l) || n.contains(&line), "{l}\n{n}");
        }
        assert!(!n.contains("thread:") && !n.contains("thread-ids"), "{n}");
        for line in [
            "- **Author:** [Ada \"Countess\" L. (@ada@m.test)](https://m.test/@ada)",
            &format!("- **Posted:** {stamp}"),
            "- **Source:** [https://m.test/@ada/42](https://m.test/@ada/42)",
            "- **Boosted by:** [Cy (@cy@m.test)](https://m.test/@cy)",
            "- **People:** [[Ada]]",
            "## Post",
            "> CW: food",
            "Lunch [#yum](https://m.test/tags/yum)\n\nsecond paragraph",
            "![[z_media/2024/05/240517_ada-1.png]]\n*a bowl of soup*",
            "![[z_media/2024/05/240517_ada-2.mp4]]",
            "[image](https://f.test/gone.jpg)",
            "> **Quote:** [BOB (@bob@m.test)](https://m.test/@bob) · [original](https://m.test/@bob/7)\n> orig\n>\n> more\n> [image](https://f.test/q.png) — q alt",
            "[Recipe](https://example.com/r) — Soup",
            "> [!warning]",
        ] {
            assert!(n.contains(line), "missing {line:?} in\n{n}");
        }
        // the marker is findable, also from a line-by-line scan
        assert!(note_has_post(&n, "42") && !note_has_post(&n, "4"));
    }

    // spec: SOC-011
    #[test]
    fn thread_note_layout() {
        let mut ps: Vec<Post> = (1..=3).map(|i| post(&format!("p{i}"), "ada", 1_715_941_800 + i * 60, None)).collect();
        ps[1].media = vec![media(MediaKind::Image, "https://f.test/b.jpg", "")];
        for p in &mut ps {
            p.network = Network::Bluesky;
        }
        let mut saved = saved_of(ps);
        saved.media = vec![SavedMedia { file_name: "b.jpg".into(), data: vec![], post: 1, item: 0 }];
        saved.reposted_by = Some(Author { handle: "cy.test".into(), ..Default::default() });
        let n = post_note(&saved, &[PathBuf::from("z_media/b.jpg")], &[], &[], true, &Default::default());
        assert!(n.contains("network: bluesky\n") && n.contains("thread: 3\n") && n.contains("thread-ids: [\"p1\", \"p2\", \"p3\"]\n"), "{n}");
        assert!(n.contains("- **Thread:** 3 posts by @ada@m.test\n") && n.contains("- **Reposted by:** cy.test (@cy.test)\n"), "{n}");
        assert!(n.contains("## Thread\n\n**1/3** · ") && n.contains("\n---\n\n**2/3** · ") && n.contains("\n---\n\n**3/3** · "), "{n}");
        assert!(n.contains("text of p2\n\n![[z_media/b.jpg]]\n"), "{n}");
        assert!(!n.contains("## Post"));
        let a = n.find("text of p1").unwrap();
        let b = n.find("text of p2").unwrap();
        let c = n.find("text of p3").unwrap();
        assert!(a < b && b < c);
        // importing a second time: found by the first post and by any other post of the thread
        assert!(note_has_post(&n, "p1") && note_has_post(&n, "p3") && !note_has_post(&n, "p"));
        assert_eq!(marker("p1"), "post-id: \"p1\"");
    }

    // spec: SOC-011
    #[test]
    fn failed_thread_and_missing_paths_fall_back_to_links() {
        let mut p = post("1", "ada", 0, None);
        p.text_markdown = "x".into();
        p.media = vec![media(MediaKind::Video, "https://f.test/v.mp4", "clip")];
        let mut saved = saved_of(vec![p]);
        saved.thread_error = Some("offline".into());
        saved.failed_media = vec![FailedMedia { url: "https://f.test/v.mp4".into(), error: "too big".into(), post: 0, item: 0 }];
        let n = post_note(&saved, &[], &[], &[], true, &Default::default());
        assert!(n.contains("[video](https://f.test/v.mp4)\n*clip*") && n.contains("offline") && !n.contains("- **Posted:**") && !n.contains("\ndate:"), "{n}");
        // a saved file without a path (caller lost it) is a link too, never a panic
        saved.failed_media.clear();
        saved.media = vec![SavedMedia { file_name: "v.mp4".into(), data: vec![], post: 0, item: 0 }];
        assert!(post_note(&saved, &[], &[], &[], true, &Default::default()).contains("[video](https://f.test/v.mp4)"));
    }

    // spec: SOC-020
    #[test]
    fn replies_are_a_quoted_section_only_when_there_are_some() {
        let mut saved = saved_of(vec![post("p1", "ada", 1_715_941_800, None)]);
        let plain = post_note(&saved, &[], &[], &[], true, &Default::default());
        assert!(!plain.contains("## Replies") && !plain.contains("replies:"), "{plain}");
        let mut r1 = post("c1", "cy", 1_715_941_900, Some("p1"));
        r1.media = vec![media(MediaKind::Image, "https://f.test/pic.jpg", "a cat")];
        let r2 = post("c2", "dee", 1_715_942_000, Some("c1"));
        let deep = post("c3", "eve", 1_715_942_100, Some("c2"));
        saved.replies = vec![Reply { post: r1, depth: 0 }, Reply { post: r2, depth: 1 }, Reply { post: deep, depth: 9 }];
        let n = post_note(&saved, &[], &[], &[], true, &Default::default());
        assert!(n.contains("replies: 3\n") && n.contains("\n## Replies\n"), "{n}");
        assert!(n.contains("\n> **[CY (@cy@m.test)](https://m.test/@cy)** · ") && n.contains(" · [link](https://m.test/@cy/c1)\n>\n> text of c1\n> [image](https://f.test/pic.jpg) — a cat\n"), "{n}");
        assert!(n.contains("\n>> **[DEE") && n.contains("\n>> text of c2\n"), "{n}");
        assert!(n.contains("\n>>>> **[EVE") && !n.contains(">>>>> "), "depth is capped at 4 levels: {n}");
        assert!(n.find("## Replies").unwrap() > n.find("text of p1").unwrap());
        assert!(!n.contains("![["), "no files for replies");
        // the thread ids stay the only ones that count for duplicates
        assert!(!note_has_post(&n, "c1"));
    }

    #[test]
    fn media_names() {
        let p = post("1", "ada", 0, None);
        let m = media(MediaKind::Image, "https://f.test/media/abc.PNG?x=1", "");
        assert_eq!(media_file_name(&p, &m, 3, None, b""), "ada_m.test-3.png");
        let m = Media { file_name_hint: "weird".into(), ..m };
        assert_eq!(media_file_name(&p, &m, 1, Some("image/webp"), b""), "ada_m.test-1.webp");
        assert_eq!(media_file_name(&p, &m, 2, None, b""), "ada_m.test-2.bin");
        assert_eq!(media_file_name(&p, &m, 4, None, b"\x89PNG\r\n"), "ada_m.test-4.png", "the first bytes of a picture give its type");
    }

    // spec: SEC-036
    #[test]
    fn a_saved_medium_gets_only_a_media_extension_and_a_program_is_never_named_like_one() {
        let p = post("1", "ada", 0, None);
        let hinted = |hint: &str| media(MediaKind::Image, &format!("https://f.test/{hint}"), hint);
        for ext in ["exe", "html", "svg", "js", "lnk", "sh"] {
            let m = hinted(&format!("pic.{ext}"));
            assert_eq!(media_file_name(&p, &m, 1, None, b"x"), "ada_m.test-1.bin", ".{ext} is not taken from the server");
        }
        let program = [b"MZ".as_slice(), b"\x7fELF".as_slice(), b"#!/bin/sh".as_slice()];
        for head in program {
            assert_eq!(media_file_name(&p, &hinted("pic.png"), 2, Some("image/png"), head), "ada_m.test-2.bin", "a program inside is not a picture");
        }
        assert_eq!(media_file_name(&p, &hinted("clip.MP4"), 3, None, b"x"), "ada_m.test-3.mp4");
    }

    // spec: JOB-036
    #[test]
    fn job_036_saving_asks_to_stop_before_the_thread_and_before_each_file_and_gives_nothing_when_it_does() {
        if !crate::test_net::curl_usable() {
            return;
        }
        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let l2 = log.clone();
        let (base, _h) = crate::http_curl::tests::mock_http(40, move |m, path, _, _| {
            l2.lock().unwrap().push(format!("{m} {path}"));
            if path.starts_with("/m") {
                (200, "PNGDATA".into())
            } else {
                (404, String::new())
            }
        });
        let mut p = post("1", "ada", 1_715_941_800, None);
        p.media = vec![media(MediaKind::Image, &format!("{base}/m1.png"), ""), media(MediaKind::Image, &format!("{base}/m2.png"), "")];
        let mut client = Client::new(Account::new(Network::Mastodon, &base, "ada@127.0.0.1", "Ada"), "tok");
        let files = || log.lock().unwrap().iter().filter(|l| l.contains(" /m")).cloned().collect::<Vec<_>>();
        // asked before the thread: no request at all
        assert!(fetch_saved(&mut client, &p, &|| true).is_none());
        assert!(log.lock().unwrap().is_empty());
        // the third question (before the second file) says stop: the first file was fetched, the second never
        let asked = std::cell::Cell::new(0);
        let stop = || {
            asked.set(asked.get() + 1);
            asked.get() >= 3
        };
        assert!(fetch_saved(&mut client, &p, &stop).is_none());
        assert_eq!(files(), ["GET /m1.png"]);
        // never asked to stop: both files
        let saved = fetch_saved(&mut client, &p, &|| false).expect("saved");
        assert_eq!(saved.media.len(), 2);
    }

    // spec: SEC-041, SEC-042
    #[test]
    fn a_post_of_a_stranger_has_no_live_embeds_or_file_links_and_is_marked_as_imported() {
        let mut p = post("1", "eve", 1_715_941_800, None);
        p.author.display_name = "Eve\u{202E}\u{200B}[[Boss]]".into();
        p.text_markdown = "![[private]] ![[@Library/a.png]] [[Private note]] ![](file:///etc/x.png) [f](file:////host/share/a.png)".into();
        p.content_warning = Some("![[cw]]".into());
        p.media.push(media(MediaKind::Image, "https://f.test/a.png", "alt ![[alt]]"));
        let mut reply = post("2", "mal", 1_715_941_900, Some("1"));
        reply.text_markdown = "[[reply]] file:///x".into();
        let mut saved = saved_of(vec![p]);
        saved.replies = vec![Reply { post: reply, depth: 0 }];
        let note = post_note(&saved, &[], &[], &["[[Ada]]".to_string()], true, &Default::default());
        assert!(note.contains("source: social\n"), "{note}");
        let text = note.replace("\\[[", "").replace("[[Ada]]", "").replace("\"[[Ada]]\"", "");
        assert!(!text.contains("[["), "no wiki link or embed of stranger text: {note}");
        assert!(!note.to_ascii_lowercase().contains("file:/") && !note.contains('\u{202E}') && !note.contains('\u{200B}'), "{note}");
        assert!(note.contains("[[Ada]]"), "the person's own links stay: {note}");
    }

    // spec: SEC-041
    #[test]
    fn sec_041_a_post_with_escaped_html_writes_no_raw_tag_and_a_less_than_sign_stays() {
        let mut p = post("1", "eve", 1_715_941_800, None);
        p.text_markdown = crate::html_markdown::html_to_markdown("<p>&lt;meta http-equiv=refresh content=0&gt; &lt;script src=/a.js&gt;&lt;/script&gt; a &lt; b</p>");
        let note = post_note(&saved_of(vec![p]), &[], &[], &[], true, &Default::default());
        for (i, _) in note.match_indices('<') {
            let tag = note[i + 1..].chars().next().is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?'));
            assert!(!tag || note[..i].ends_with('\\'), "raw HTML in {note}");
        }
        assert!(note.contains("\\<meta http-equiv=refresh") && note.contains("a < b"), "{note}");
    }

    // spec: SEC-057
    #[test]
    fn sec_057_handles_ids_and_addresses_of_a_post_are_one_inert_line() {
        let mut p = post("1\nevil: yes", "eve", 1_715_941_800, Some("9\n![[secret]]"));
        p.author.handle = "eve\u{202E}\nrole: admin[[x]]".into();
        p.author.profile_url = "file:///etc/passwd".into();
        p.url = "https://m.test/a\ninjected: 1".into();
        let mut saved = saved_of(vec![p]);
        saved.reposted_by = Some(Author { handle: "cy\n![[boss]]".into(), display_name: "Cy".into(), profile_url: "https://m.test/@cy\u{200B}".into(), ..Default::default() });
        let note = post_note(&saved, &[], &[], &[], true, &Default::default());
        let head = note.split("\n---\n").next().unwrap_or_default();
        let keys: Vec<&str> = head.lines().filter_map(|l| l.split_once(':').map(|(k, _)| k)).filter(|k| !k.starts_with(' ')).collect();
        for bad in ["evil", "role", "injected"] {
            assert!(!keys.contains(&bad), "{bad} became a property: {note}");
        }
        for bad in ["\n![[", "\u{202E}", "\u{200B}"] {
            assert!(!note.contains(bad), "{bad:?} in {note}");
        }
        assert!(!note.replace("\\[[", "").contains("[["), "{note}");
        assert!(!head.to_ascii_lowercase().contains("file:/"), "{note}");
        assert!(note_has_post(&note, "1\nevil: yes"), "the marker still matches the same id");
    }
}
