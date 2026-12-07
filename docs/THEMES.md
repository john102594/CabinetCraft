# Themes

CabinetCraft uses a runtime palette for the shell (bars, panels, fields, text, accent, viewport and
grid). Themes are chosen in **Settings → Appearance** and saved in `settings.json` next to the other
preferences.

## Built-in themes

| Id | Label | Type |
|---|---|---|
| `cabinetcraft-dark` | CabinetCraft Dark | dark |
| `cabinetcraft-light` | CabinetCraft Light | light |
| `vscode-dark-plus` | VS Code Dark+ | dark |
| `vscode-light-plus` | VS Code Light+ | light |

The dark theme is the default. A custom copy can be edited colour by colour; **Reset to CabinetCraft
Dark** returns to the original palette.

## Colour editor

**Settings → Appearance → Edit colours** exposes every token:

| Token | Used for |
|---|---|
| Bars / Deep bars | top toolbar, menu strip, document tabs |
| Panels | side panels and window bodies |
| Active tab | selected document tab |
| Controls / Hover / Borders | buttons, inputs, separators |
| Text / Dim text / Faint text | labels and secondary text |
| Accent | selection, focus, active controls |
| Fields | text inputs and number fields |
| Viewport | 3D canvas background |
| Grid / Grid major | 3D floor grid, minor and major lines |

Edits apply immediately. The first edit marks the theme as **Custom**; the colours are stored in
`settings.json` under `custom_theme`, so they survive restarts and do not depend on the source file.

## Importing VS Code themes

**Settings → Appearance → Import VS Code theme…** accepts:

- a colour-theme `.json` (JSONC comments and trailing commas are allowed);
- a `.vsix` extension package; every theme declared in `extension/package.json` is listed for
  choosing;
- a `package.json` that declares `contributes.themes`.

The importer maps the UI-relevant keys:

| CabinetCraft token | VS Code keys (first match wins) |
|---|---|
| bars | `activityBar.background`, `titleBar.activeBackground`, `editor.background` |
| deep bars | `editor.background`, `sideBar.background` |
| panels | `sideBar.background`, `editorGroup.background`, `editor.background` |
| active tab | `tab.activeBackground`, `editor.background` |
| controls | `button.secondaryBackground`, `input.background`, `editorWidget.background` |
| hover | `list.hoverBackground`, `button.background`, `editor.selectionBackground` |
| borders | `panel.border`, `contrastBorder`, `editorGroup.border` |
| text | `foreground`, `editor.foreground`, `sideBar.foreground` |
| dim / faint text | `descriptionForeground`, `disabledForeground` |
| accent | `focusBorder`, `button.background`, `activityBarBadge.background` |
| fields | `input.background`, `editorWidget.background`, `editor.background` |
| viewport | `editor.background`, `sideBar.background` |
| grid | `editorLineNumber.foreground`, `editorIndentGuide.background`, `panel.border` |
| grid major | `editorIndentGuide.activeBackground`, `editorLineNumber.activeForeground`, `panel.border` |

`type` (or the VSIX `uiTheme`) selects the dark or light base; missing keys keep the base palette.

### Limitations

- VS Code themes are made for a text editor. `tokenColors` (syntax highlighting) has no equivalent
  in a CAD application and is ignored.
- `include` chains in a theme file are not followed; use the resolved theme JSON instead.
- 3D material colours and textures belong to the project materials, not to the UI theme.
- The importer reads local files only. It does not download from the VS Code Marketplace; download
  the `.vsix` first and import it.

## Files

- Settings: `~/.config/cabinetcraft/settings.json` (or `%APPDATA%\cabinetcraft` on Windows), fields
  `theme`, `theme_name`, `custom_theme`.
- An imported theme path is stored in `theme` only while it is active; choosing a colour from the
  editor stores the resolved palette in `custom_theme`, so moving or deleting the source file does
  not break the theme.
