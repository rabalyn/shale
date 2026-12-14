# ADR-0078: The LaTeX compile and the LaTeX templates move into an engine add-on

Status: accepted by the owner on 2026-12-13 for the decisions below; the items marked "to confirm" were decided by the orchestrator and wait for the owner.

Issue: #1239. Follows [ADR-0073](0073-engine-contribution-point.md) (decision 9), [ADR-0077](0077-addon-sdk-and-two-classes.md).

## Decisions

1. **LaTeX copies ADR-0073 option 1 for the compile.** The host writes `main.tex`, the pictures, the font files and a template set's folders into a read-only input folder and calls `engine/compile` of an add-on whose engine accepts `latex` (`crates/shale-addon-latex`, helper `shale-source-latex`). The helper runs LuaLaTeX and biber in its sandbox (no network, no vault, the TeX trees read-only, EXT-269) and answers with the diagnostics of the log. The run loop, the log parsers, the private font cache and the environment left the host.
2. **The templates move too** (owner: "Templates too"). The catalogue data is in the add-on's package (`[catalogue]`, EXT-272); building a set from an archive, including docstrip, runs in the helper (`templates/build`, EXT-273).
3. **Shale downloads** (owner B2): the host fetches and checks the SHA-256, the helper (no network) parses the archive as hostile input, the host checks what it proposes again and places it in the vault (EXT-274).
4. **The writer stays in the host.** It reads the vault (notes, pictures, bibliographies, the person's fonts) and an add-on must never see the vault; the host hands over only the prepared folder.
5. **Keep the sandbox** (owner A): where the add-on runs in process (Windows until #1046; macOS until #1046, which now runs the helper in its Seatbelt sandbox, whose profile the TeX programs inherit) it gets the host's confined starter for the TeX programs (`ConfinedPrograms`, EXT-271, EXT-279), never its own plain one. The shipped Linux build links no add-on crate.
6. **The `Programs` trait lives in the protocol crate**, because the host never names the SDK (EXT-250). This bends EXT-253's "wire contract only". Decided by the orchestrator, owner to confirm.
7. **The process-group kill** of what a run started is the helper's (#1308, EXT-270).
8. **Typst's templates follow the same way in #1310** (owner B1, "Move Typst's too"), so the two engines match.
9. **Owner to confirm** (decided by the orchestrator):
   - The add-on is not installed by default; without it the LaTeX places show the note of EXT-187 with an install button (EXT-275), and `export pdf --engine latex` prints a hint and exits 1.
   - The TeX Live install, the probes and the font names database stay in the host (EXT-280); the TeX Live install reads the add-on's package list.
   - A 600 s wall for a compile with 120 s per run.
   - The font cache is copied into the helper's scratch folder; the log it returns is capped (2 MB).
   - A system TeX on `PATH` is used as before.
   - Sets already in a vault stay as files, untouched.
   - The thesis set goes with the catalogue; Shale's own thesis import still needs no add-on.
   - A local zip or folder import goes through the helper too.

## Consequences

- `pdf::tex` no longer imports `extension`: the export hands a `Job` to a `Compiler` and a `BuildRun` to a `Builder` (`pdf/tex/addon.rs`); `latex_engine` (shell layer) implements them with a ticket.
- The benchmark `pdf.export.note.latex` guards against a slower export (EXT-278, BUILD-070).
