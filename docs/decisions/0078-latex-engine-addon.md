# ADR-0078: The LaTeX compile and the LaTeX templates move into an engine add-on

Status: accepted by the owner on 2026-12-13 for the decisions below; the items that the orchestrator decided (decision 6 and the list of decision 9) were confirmed by the owner on 2026-12-14.

Issue: #1239. Follows [ADR-0073](0073-engine-contribution-point.md) (decision 9), [ADR-0077](0077-addon-sdk-and-two-classes.md).

## Decisions

1. **LaTeX copies ADR-0073 option 1 for the compile.** The host writes `main.tex`, the pictures, the font files and a template set's folders into a read-only input folder and calls `engine/compile` of an add-on whose engine accepts `latex` (`crates/shale-addon-latex`, helper `shale-source-latex`). The helper runs LuaLaTeX and biber in its sandbox (no network, no vault, the TeX trees read-only, EXT-269) and answers with the diagnostics of the log. The run loop, the log parsers, the private font cache and the environment left the host.
2. **The templates move too** (owner: "Templates too"). The catalogue data is in the add-on's package (`[catalogue]`, EXT-272); building a set from an archive, including docstrip, runs in the helper (`templates/build`, EXT-273).
3. **Shale downloads** (owner B2): the host fetches and checks the SHA-256, the helper (no network) parses the archive as hostile input, the host checks what it proposes again and places it in the vault (EXT-274).
4. **The writer stays in the host.** It reads the vault (notes, pictures, bibliographies, the person's fonts) and an add-on must never see the vault; the host hands over only the prepared folder.
5. **Keep the sandbox** (owner A): where the add-on runs in process (Windows until #1046; macOS until #1046, which now runs the helper in its Seatbelt sandbox, whose profile the TeX programs inherit) it gets the host's confined starter for the TeX programs (`ConfinedPrograms`, EXT-271, EXT-279), never its own plain one. The shipped Linux build links no add-on crate.
6. **The `Programs` trait lives in the protocol crate**, because the host never names the SDK (EXT-250). This bends EXT-253's "wire contract only". Decided by the orchestrator; **confirmed by the owner on 2026-12-14**, on the condition that Shale itself never depends on the SDK, through any chain of crates (EXT-250; a guard test walks the whole dependency graph). The owner's words:
   > "an interface is fine for me if that ensures that the latex export / addon is not running inside shale, a malicious tex plugin we pulled has no power at all, since it only sees the tex installation and gets at most access to the provided notes content that is coming to the tex-export pipeline. I want to stay on the rule that shale itself is not dependant on the sdk."
7. **The process-group kill** of what a run started is the helper's (#1308, EXT-270).
8. **Typst's templates follow the same way in #1310** (owner B1, "Move Typst's too"), so the two engines match.
9. **Confirmed by the owner on 2026-12-14** (decided by the orchestrator):
   - The add-on is not installed by default; without it the LaTeX places show the note of EXT-187 with an install button (EXT-275), and `export pdf --engine latex` prints a hint and exits 1.
   - The TeX Live install, the probes and the font names database stay in the host (EXT-280); the TeX Live install reads the add-on's package list.
   - A 600 s wall for a compile with 120 s per run.
   - The font cache is copied into the helper's scratch folder; the log it returns is capped (2 MB).
   - A system TeX on `PATH` is used as before.
   - Sets already in a vault stay as files, untouched.
   - The thesis set goes with the catalogue; Shale's own thesis import still needs no add-on.
   - A local zip or folder import goes through the helper too.

## Where it runs, per system

What the add-on's sandbox keeps depends on the system; nothing here claims more than is built.

- **Linux:** the add-on runs as its own program, `shale-source-latex`, inside the add-on sandbox (EXT-269: Landlock and seccomp, no network, the input folder read-only, the scratch and output folders writable). LuaLaTeX and biber are its children and stay inside that sandbox. It is not inside Shale's process, and the shipped `shale` links no add-on crate and so not the SDK. The real-sandbox tests of the claim are `src/extension/engine/confinement_tests.rs` (EXT-269).
- **macOS and Windows, until #1046:** the add-on's code is linked into Shale and runs **in Shale's process** (the in-process transport, EXT-107, EXT-279). It is Shale's own first-party code, not a downloaded plugin. Every program it starts (LuaLaTeX, biber, docstrip) goes through the host's confined starter (`ConfinedPrograms`, which calls `program::confined`): Seatbelt (`sandbox-exec`) on macOS and the AppContainer on Windows, with the same read set as before #1239. Where the system cannot confine a program (SEC-061), it runs unconfined and Shale shows its notice; that is unchanged from before #1239. These sandboxes are not yet verified on a real Mac or Windows (EXT-068, EXT-069, #1046).
- **What this means for a hostile TeX package:** on every system it runs inside the confined LuaLaTeX. On macOS and Windows the reading of template archives (CTAN zip unpacking, building a set) runs in Shale's process until #1046 moves the add-on out; the archive caps still apply there.
- **The owner's condition (2026-12-14) and the in-process add-on crates:** on macOS and Windows the in-process add-on crates are dependencies of `shale`, and they are built on the SDK, so on those two systems the host does link the SDK through them. The guard test `tests/sdk_not_in_shale.rs` checks the dependency graph of the system it is built for: it passes on Linux and **fails on purpose on macOS and Windows** until #1046 moves the in-process add-ons out of Shale (owner, 2026-12-14: "let it fail. we are working on fixing this already."). Its passing there is a done-criterion of #1046.

## Consequences

- `pdf::tex` no longer imports `extension`: the export hands a `Job` to a `Compiler` and a `BuildRun` to a `Builder` (`pdf/tex/addon.rs`); `latex_engine` (shell layer) implements them with a ticket.
- The benchmark `pdf.export.note.latex` guards against a slower export (EXT-278, BUILD-070).
