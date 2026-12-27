//! Built-in documentation for the in-app assistant: CLI usage, every command reference and the
//! shop design guide compiled into the binary (no external skill file).

use std::sync::OnceLock;

use cabinetcraft_core::{assembly, design, drawing_doc, render_doc};

/// Shop guide: units, vocabulary, construction rules, workflow and in-app tools.
const GUIDE: &str = r#"# CabinetCraft built-in guide

## Glossary and units

- Commands take millimetres (mm). Report sizes to the user in centimetres with one decimal; only the 0.4 mm edge banding and machine formats stay in mm.
- Shop vocabulary: bajo puertas, bajo cajones (cajonera), bajo pileta, mueble superior, alacena, armario, gola, canto, zócalo, estante, manija, mesada.
- Gola: handleless profile. Use a gola method (Gola 35 / Gola 25) or `style: "gola"`; never fake a gola with a gap. A method's `gola` holds strip, lip, setback and gap.
- Canto (edge banding): only 2 mm banding trims the blank; 0.4 mm is applied over the cut size. `door_edge` sets a door banding different from the carcass.

## Construction rules

- The manufacturing method owns the construction: `carcass` is `{top, back, rear_rail}`; `priority` is `sides` (laterales corridos: sides full height, top and bottom between them) or `top-bottom` (superior e inferior corridos: top and bottom full width, sides between them); `doors` and `drawers` rules carry the gaps; `gola` is the optional handleless profile.
- Read `catalog` once for materials, edges, hardware, methods, mounts and templates.
- Reuse before creating: compare the required rules field by field; use an existing method by name, `method.set` a near match, and `method.add` only when none satisfies (named by its rule, e.g. "Gola 35"). Method name and material are not rules.
- Materials and edges: `material.use` / `edge.use` copy from the global library into the project; `material.add` / `edge.add` create a project entry only when missing.
- An open base unit (no top or back panel, 70 mm rear rails) uses a method whose `carcass` is `{top: false, back: false, rear_rail: 70}` — never an exploded cabinet.
- A kitchen is several modules in one `.cabprj` project, never one big cabinet. Each module is its own part.

## Workflow

1. Look first: call `parts` to read the live document (panels, sizes, materials, edges, holes, grooves; for a project every resolved part with its owner). The open document is the source of truth.
2. Confirm the brief before building: dimensions (width × height × depth in mm), door/front method (gola, tirador/handle or push) and carcass priority (sides or top-bottom). Ask for anything missing from the chat. For a kitchen confirm each module.
3. Keep the design consistent: choose the method and materials from the libraries, then add cabinets, panels, doors, drawers and shelves with the exact command parameters from the reference above.
4. Batch: several independent `command` calls in one reply run in order; prefer one well-formed call over many small ones. Never invent a command name or parameter.
5. A failed command leaves the document unchanged: read the error, fix the arguments and retry. Do not repeat a call that already succeeded.
6. Verify and report: call `parts` (and `check` on a part, `project.validate` on a project) before finishing; fix warnings; state exactly what changed. Destructive commands (`*.remove`, etc.) need explicit confirmation from the user.

## In-app tools

The chat is connected to the open document only (no files or MCP):
- `parts`: live panel/part list of the open part or project.
- `catalog`: all libraries in one read-only call.
- `command`: one design command on a part document or one assembly command on a project document; each call is undoable in the window.
"#;

/// Complete built-in reference: CLI usage, every command by scope and the shop guide.
pub(crate) fn reference() -> &'static str {
    static TEXT: OnceLock<String> = OnceLock::new();
    TEXT.get_or_init(|| {
        let mut out = String::new();
        out.push_str("# CabinetCraft CLI reference (built in)\n\n## CLI usage\n\n");
        out.push_str(cabinetcraft_cli::USAGE);
        out.push_str("\n\n## Commands\n");
        for (scope, list) in [
            ("design", design::COMMANDS),
            ("assembly", assembly::COMMANDS),
            ("drawing", drawing_doc::COMMANDS),
            ("render", render_doc::COMMANDS),
        ] {
            out.push_str(&format!("\n### {scope} commands\n\n"));
            for (name, help) in list {
                out.push_str(&format!("- `{name}` — {help}\n"));
            }
        }
        out.push('\n');
        out.push_str(GUIDE);
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_includes_the_usage_and_every_command() {
        let text = reference();
        assert!(text.contains("cabinetcraft mcp"));
        for (scope, list) in [
            ("design", design::COMMANDS),
            ("assembly", assembly::COMMANDS),
            ("drawing", drawing_doc::COMMANDS),
            ("render", render_doc::COMMANDS),
        ] {
            assert!(text.contains(&format!("### {scope} commands")));
            for (name, _) in list {
                assert!(
                    text.contains(&format!("- `{name}` — ")),
                    "missing command {name} in the built-in reference"
                );
            }
        }
    }

    #[test]
    fn reference_embeds_the_shop_guide() {
        let text = reference();
        assert!(text.contains("laterales corridos"));
        assert!(text.contains("superior e inferior corridos"));
        assert!(text.contains("top-bottom"));
        assert!(text.contains("Gola 35"));
        assert!(text.contains("never fake a gola with a gap"));
        assert!(text.contains("in-app tools") || text.contains("In-app tools"));
    }
}
