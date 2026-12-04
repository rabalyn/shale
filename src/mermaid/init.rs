//! The `%%{init: {...}}%%` directive of a block (MERM-022). The crate parses it (`ParseOutput::init_config`) but never
//! applies it, so Shale does: `theme` picks the starting set of the crate and `themeVariables` override single
//! colours of the crate's [`Theme`]. A value that is not a colour is ignored. The font and its size stay Shale's: they
//! are what the text is measured with, and the painter draws in the editor font anyway.

use super::theme::{css_color, set_pie, Colors, PIE_DARK, PIE_LIGHT};
use mermaid_rs_renderer::Theme;
use serde_json::Value;

/// The `themeVariables` that Shale reads and the field of the [`Theme`] each one sets.
fn variable<'a>(t: &'a mut Theme, name: &str) -> Option<&'a mut String> {
    Some(match name {
        "primaryColor" | "mainBkg" | "nodeBkg" => &mut t.primary_color,
        "primaryTextColor" | "nodeTextColor" => &mut t.primary_text_color,
        "primaryBorderColor" | "nodeBorder" => &mut t.primary_border_color,
        "lineColor" => &mut t.line_color,
        "secondaryColor" => &mut t.secondary_color,
        "tertiaryColor" => &mut t.tertiary_color,
        "textColor" => &mut t.text_color,
        "background" => &mut t.background,
        "edgeLabelBackground" => &mut t.edge_label_background,
        "clusterBkg" => &mut t.cluster_background,
        "clusterBorder" => &mut t.cluster_border,
        "actorBkg" => &mut t.sequence_actor_fill,
        "actorBorder" => &mut t.sequence_actor_border,
        "actorLine" | "signalColor" => &mut t.sequence_actor_line,
        "noteBkgColor" | "noteBkg" => &mut t.sequence_note_fill,
        "noteBorderColor" => &mut t.sequence_note_border,
        "activationBkgColor" => &mut t.sequence_activation_fill,
        "activationBorderColor" => &mut t.sequence_activation_border,
        _ => return None,
    })
}

/// What a block's init directive changed, for the tests and the cache key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Applied {
    /// the named theme that was applied
    pub theme: Option<String>,
    /// the `themeVariables` that were read, by name
    pub variables: Vec<String>,
}

/// Apply the init directive `init` (the object inside `%%{init: ...}%%`) to `theme`, whose base is `colors`.
pub fn apply(theme: &mut Theme, colors: &Colors, init: &Value) -> Applied {
    let mut applied = Applied::default();
    if let Some(name) = init.get("theme").and_then(Value::as_str) {
        // the named theme of the crate; `base` and `default` are Mermaid's own light set, `dark` its dark one
        let named = match name.trim().to_ascii_lowercase().as_str() {
            "default" | "base" => Some(Theme::mermaid_default()),
            "dark" => Some(Theme::dark()),
            "forest" => Some(Theme::forest()),
            "neutral" => Some(Theme::neutral()),
            _ => None,
        };
        if let Some(named) = named {
            let (font_family, font_size) = (theme.font_family.clone(), theme.font_size);
            *theme = named;
            theme.font_family = font_family;
            theme.font_size = font_size;
            let dark = name.trim().eq_ignore_ascii_case("dark");
            set_pie(theme, if dark { &PIE_DARK } else { &PIE_LIGHT }, &Colors { dark, ..colors.clone() });
            applied.theme = Some(name.trim().to_ascii_lowercase());
        }
    }
    if let Some(vars) = init.get("themeVariables").and_then(Value::as_object) {
        for (name, value) in vars {
            let Some(text) = value.as_str() else { continue };
            if css_color(text).is_none() {
                continue;
            }
            if let Some(field) = variable(theme, name) {
                *field = text.trim().to_string();
                applied.variables.push(name.clone());
            } else if let Some(n) = name.strip_prefix("pie").and_then(|n| n.parse::<usize>().ok()).filter(|n| (1..=12).contains(n)) {
                theme.pie_colors[n - 1] = text.trim().to_string();
                applied.variables.push(name.clone());
            }
        }
    }
    applied
}

#[cfg(test)]
#[path = "init_tests.rs"]
mod tests;
