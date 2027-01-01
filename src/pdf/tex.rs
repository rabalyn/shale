//! PDF export through LaTeX templates (ADR-0019, TEX): finding a LuaLaTeX (`engine`), the managed
//! TeX Live (`install`), compiling with LuaLaTeX and biber (`compile`) and the Settings → Add-ons → LaTeX page
//! (`settings_ui`), the template sets in the vault (`sets`, `import`, `archive`, `sets_ui`). The
//! writer and the dialog come with #281 and #282; the test stack is `tests/tex-env/`.

pub mod addon;
pub mod board;
mod body;
pub mod book;
mod callout;
pub mod catalogue;
pub mod compile;
pub(crate) mod confine;
mod ctan;
pub mod dialog;
pub mod engine;
pub mod fonts;
pub mod import;
mod inline;
pub mod install;
pub mod newdoc;
pub mod newdoc_ui;
pub mod sets;
pub mod sets_ui;
pub mod settings_ui;
pub mod setup;
pub mod setup_ui;
pub mod thesis;
pub(crate) mod tool_policy;
pub mod writer;

pub use engine::TexConfig;

#[cfg(test)]
mod board_env_tests;
#[cfg(test)]
mod board_tests;
#[cfg(test)]
mod book_env_tests;
#[cfg(test)]
mod book_tests;
#[cfg(test)]
mod catalogue_addon_tests;
#[cfg(test)]
mod catalogue_env_tests;
#[cfg(test)]
mod catalogue_tests;
#[cfg(test)]
pub(crate) mod compile_tests;
#[cfg(test)]
mod confine_tests;
#[cfg(test)]
mod ctan_tests;
#[cfg(test)]
mod diagram_embed_tests;
#[cfg(test)]
mod diagram_tests;
#[cfg(test)]
mod engine_tests;
#[cfg(test)]
mod env_tests;
#[cfg(test)]
mod export_ui_tests;
mod fit;
#[cfg(test)]
mod fit_tests;
#[cfg(test)]
mod fonts_tests;
#[cfg(test)]
mod import_tests;
#[cfg(test)]
mod install_tests;
#[cfg(test)]
mod newdoc_tests;
#[cfg(test)]
mod newdoc_ui_tests;
mod overflow;
#[cfg(test)]
mod overflow_tests;
#[cfg(test)]
mod pdf_text;
#[cfg(test)]
mod person_tests;
#[cfg(test)]
mod sets_env_tests;
#[cfg(test)]
mod sets_tests;
#[cfg(test)]
mod sets_ui_tests;
#[cfg(test)]
mod settings_ui_tests;
#[cfg(test)]
mod setup_env_tests;
#[cfg(test)]
mod setup_tests;
#[cfg(test)]
mod setup_ui_tests;
#[cfg(test)]
mod svg_tests;
#[cfg(test)]
pub(crate) mod test_addon;
#[cfg(test)]
mod thesis_env_tests;
#[cfg(test)]
mod thesis_set_tests;
#[cfg(test)]
mod thesis_tests;
#[cfg(test)]
mod tool_policy_tests;
#[cfg(test)]
mod writer_env_tests;
#[cfg(test)]
pub(crate) mod writer_tests;
