//! The review and the overwrite of a refused page against the real stock XWiki of `tests/xwiki-env/` (XWIKI-183, XWIKI-188, EXT-328, EXT-329, #1179, #1414): a colleague
//! (the administrator's login) edits a page Shale made; the push refuses it; the review shows both texts; a confirmation of what was shown writes it by the guarded save,
//! and leaves the colleague's version in the page's history; a page that the colleague changed once more after the review is not written. Run with the filter
//! `xwiki_env` (the parent module's). No real names: the pages and the people are the test stack's.

use super::{account, call, page, Rig, ADDON, ADMIN, SINK, USER};
use crate::busy::Cancel;
use crate::extension::sink::{review as host_review, run};
use crate::sinks::{choose, plan::HashCache, settings, writeback};
use crate::vault::Vault;
use shale_addon_xwiki::names::PageRef;
use shale_source_protocol::{ReviewState, SinkOverwrite};

const SPACE: &str = "ShaleEnvOverwrite";

fn rest_path(note: &str) -> String {
    format!("/wikis/xwiki{}", PageRef(vec![SPACE.to_string(), note.to_string()]).rest_path())
}

fn clean() {
    call(&account(ADMIN), "DELETE", &rest_path("Guide"), "");
    call(&account(ADMIN), "DELETE", &format!("/wikis/xwiki{}", PageRef(vec![SPACE.to_string()]).rest_path()), "");
}

fn content() -> String {
    let r = call(&account(USER), "GET", &rest_path("Guide"), "");
    super::between(&r.body, "content").to_string()
}

fn versions() -> usize {
    call(&account(USER), "GET", &format!("{}/history?number=100", rest_path("Guide")), "").body.matches("<historySummary>").count()
}

/// The colleague saves the page with `text`.
fn colleague_writes(text: &str) {
    let r = call(&account(ADMIN), "PUT", &rest_path("Guide"), &page("Guide", text));
    assert!(matches!(r.status, 201 | 202), "{}", r.body);
}

impl Rig {
    fn built(&self) -> (choose::Built, crate::vault_state::VaultSettings) {
        let vault_settings = crate::publish_rules::rules::read_settings(&self.vault).unwrap();
        let (decl, _, _) = self.addons.sink_target(ADDON, SINK).unwrap();
        let mine = settings::read(&vault_settings, ADDON, SINK);
        let vault = Vault::open(&self.vault).unwrap();
        let docs = choose::Docs { make: Some(&crate::sink_doc::make_json), render_version: &crate::actions::sink::render_version(), overlay: None };
        (choose::build_with(&vault, &vault_settings, &mine, &decl, &crate::actions::sink::render, docs, &mut HashCache::default()).unwrap(), vault_settings)
    }

    /// The review of the notes `only` as the window asks for it.
    fn review(&self, only: &[&str]) -> crate::sinks::review_window::Reviewed {
        let (built, vault_settings) = self.built();
        let (decl, helper, caps) = self.addons.sink_target(ADDON, SINK).unwrap();
        let mine = settings::read(&vault_settings, ADDON, SINK);
        let (run_id, dirs) = run::RunDirs::new(&self.data, ADDON, SINK);
        let launcher = self.addons.sink_launcher(ADDON, helper, caps, vec![dirs.input(), writeback::state_path(&self.vault, ADDON, SINK)], vec![dirs.output()]).unwrap();
        let job = host_review::Review::new(ADDON, decl, mine.values.clone(), self.vault.clone(), built.plan, (run_id, dirs), only.iter().map(|k| k.to_string()).collect());
        host_review::review(launcher, job, &Cancel::default())
    }

    /// A push of the notes `only` that carries the confirmed overwrites.
    fn push_confirmed(&self, only: &[&str], overwrite: Vec<SinkOverwrite>) -> run::Report {
        let (built, vault_settings) = self.built();
        let (decl, helper, caps) = self.addons.sink_target(ADDON, SINK).unwrap();
        let mine = settings::read(&vault_settings, ADDON, SINK);
        let (run_id, dirs) = run::RunDirs::new(&self.data, ADDON, SINK);
        let launcher = self.addons.sink_launcher(ADDON, helper, caps, vec![dirs.input(), writeback::state_path(&self.vault, ADDON, SINK)], vec![dirs.output()]).unwrap();
        let mut job = run::Push::new(ADDON, decl, mine.values.clone(), self.vault.clone(), built.plan, (run_id, dirs));
        job.only = Some(only.iter().map(|k| k.to_string()).collect());
        job.overwrite = overwrite;
        run::push(launcher, job, &Cancel::default(), &|_| {}).unwrap()
    }
}

// spec: XWIKI-183, XWIKI-188, EXT-328, EXT-329
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_183_a_colleagues_page_is_overwritten_only_as_it_was_shown_and_their_version_stays_in_the_history() {
    crate::env_lock::hold(); // the machine-wide lock of the podman stacks (DEV-034)
    clean();
    let rig = Rig::new("overwrite", SPACE, "basic", "", &[("Guide.md", b"# Guide\n\nFirst\n")]);
    rig.secret("password", USER.1);
    let first = rig.publish(&[]).unwrap();
    assert_eq!(Rig::count(&first, "created"), 1, "{}", first.text);
    // a colleague edits the page, the note changes too: the push refuses it
    colleague_writes("Their text");
    rig.write("Guide.md", "# Guide\n\nSecond\n");
    let refused = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&refused, "refused"), content()), (1, "Their text".to_string()), "{}", refused.text);
    // the review reads and writes nothing, and shows both texts
    let before = versions();
    let reviewed = rig.review(&["Guide.md"]);
    assert!(reviewed.done(), "{}", reviewed.summary);
    let shown = reviewed.pages.iter().find(|p| p.key == "Guide.md").expect("the page is reviewed");
    assert_eq!(shown.state, ReviewState::Refused);
    assert!(shown.remote_text.text.as_deref().is_some_and(|t| t.contains("Their text")) && shown.new_text.text.as_deref().is_some_and(|t| t.contains("Second")), "{shown:?}");
    assert_eq!((versions(), content()), (before, "Their text".to_string()), "a review writes nothing");
    let seen = shown.overwrite().expect("a page the push refused can be ticked");
    // the colleague changes it once more after the window: nothing is written
    colleague_writes("Their second text");
    let late = rig.push_confirmed(&["Guide.md"], vec![seen]);
    assert_eq!(late.result.stale, ["Guide.md"], "{:?}", late.result);
    assert_eq!(content(), "Their second text", "their page is as they left it");
    // a new review, a new confirmation, and the page is Shale's with their version in the history
    let again = rig.review(&["Guide.md"]);
    let seen = again.pages[0].overwrite().unwrap();
    let before = versions();
    let done = rig.push_confirmed(&["Guide.md"], vec![seen]);
    assert!(done.result.stale.is_empty() && done.result.lines.iter().any(|l| l.text.contains("overwritten, as confirmed")), "{:?}", done.result);
    assert_eq!((content().contains("Second"), versions()), (true, before + 1), "exactly one more version: theirs stays in the history");
    clean();
}
