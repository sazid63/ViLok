# ViLok for VS Code, Antigravity, and Cursor (Experimental)

Optional, declarative editor support for `.vilok` files.

## What is included

- **Language recognition:** Registers `.vilok` files as `vilok` on Windows, macOS, and Linux.
- **Syntax highlighting:** TextMate grammar (`syntaxes/vilok.tmLanguage.json`) for approved ViLok syntax: `note` lines, `if`/`otherwise`/`end if`, `repeat`/`end repeat`, `try`/`end try`, `with`, comparison phrases (`is`, `is not`, `is more than`, `is less than`, `is at least`, `is at most`), `and`/`or`, text operations, spaced `+`/`-`/`*`/`/`, signed whole numbers, and lowercase `snake_case` names (including `a`). String scopes take precedence over keywords. The grammar intentionally does not introduce scopes for experimental records, tasks, file commands, or numeric ranges; it does not classify decimal literals as whole numbers.
- **Keywords inside strings stay text:** String literals are tokenized first and close at `"` or end-of-line, so empty strings (`""`), Unicode text, and incomplete strings do not leak highlighting.
- **12 beginner snippets:** `hello`, `show`, `set`, `change`, `asktext`, `asknum`, `if`, `ifelse`, `repeat`, `counter`, `total`, and `program`.
- **Editing helpers:** Automatic indentation and folding for `if`, `repeat`, and `try` blocks, outdenting on `otherwise` and matching `end` lines, auto-closing double quotes, and lowercase `snake_case` word selection.

## Manual installation

Copy (or symlink) `editors/vscode` into your editor's extensions directory:

- **VS Code — Windows (PowerShell):**
  ```powershell
  Copy-Item -Recurse -Force .\editors\vscode "$env:USERPROFILE\.vscode\extensions\vilok-language-support-0.2.0"
  ```
- **VS Code — macOS / Linux:**
  ```sh
  cp -R ./editors/vscode ~/.vscode/extensions/vilok-language-support-0.2.0
  ```
- **Antigravity / Cursor:** Both are VS Code-compatible forks that support declarative TextMate grammar and snippet extensions using the same layout. Copy into the editor's matching extensions folder (`~/.cursor/extensions/` or Antigravity's extensions folder), or launch with `--extensionDevelopmentPath=./editors/vscode`. Live GUI verification in Cursor/Antigravity desktop windows has not yet been performed.

Restart the editor, then open any `.vilok` file (such as `examples/quiz.vilok` or `examples/shopping.vilok`).

## Testing locally without installing

Launch a temporary VS Code window with the extension loaded:

```sh
code --extensionDevelopmentPath=./editors/vscode editors/vscode/smoke-0.3.vilok
```

Use the [smoke fixture](smoke-0.3.vilok), then check in a light or dark VS Code theme:

1. The status bar shows **ViLok**. A whole line beginning with `note` has the comment scope; the words `if`, `set`, `+` and quoted text on that line do **not** receive separate keyword or string scopes. An inline `note` is **not** a comment.
2. `a` and `item_price` are selectable as complete variable names. `a` is not highlighted as a reserved keyword. Names such as `Price` and `item__price` are not treated as valid lowercase names.
3. `-3` has a single whole-number scope. The spaced `+`, `-`, `*` and `/` operators are highlighted, along with `with` and all six `is` comparison forms, `and` and `or`.
4. `show "if repeat end if and or with + - * note"` is a string throughout; `""` is an empty string, and Unicode such as `"नमस्ते café 🌍"` stays inside the string scope.
5. Pressing **Enter** after `if ...`, `repeat ... times` or `try` indents. `otherwise` and `end if`/`end repeat`/`end try` outdent. Folding markers appear for each of those three block types; nested blocks remain foldable.
6. The intentionally invalid or unapproved syntax at the bottom of the fixture stays inside `note` lines. No new scopes imply support for experimental list iteration, records, tasks or file operations. Decimal fragments should not be highlighted as whole numbers.

Run the checker on the positive fixture and the existing discount example from the repository root:

```sh
cargo run -- check editors/vscode/smoke-0.3.vilok
cargo run -- check examples/discount.vilok
cargo test --locked
```

For a JSON syntax check (Python standard library):

```sh
python -m json.tool editors/vscode/syntaxes/vilok.tmLanguage.json > /dev/null
python -m json.tool editors/vscode/language-configuration.json > /dev/null
```

TextMate highlighting is advisory; `vilok check` decides whether a program is valid. The commands above are a reproducible checklist, **not** a claim that live VS Code, Cursor, or Antigravity GUI testing has already been performed.

## Packaging a `.vsix` (optional)

If you have `@vscode/vsce` installed:

```sh
cd editors/vscode
npx @vscode/vsce package
```

This creates `vilok-language-support-0.2.0.vsix` locally (do not commit generated `.vsix` files).

## Scope and limitations

- Purely declarative: no runtime JavaScript, no language server, no telemetry, and no network requests.
- Does not replace `vilok check <file.vilok>` for verifying program correctness.
- Not yet tested live inside Cursor or Antigravity GUI windows, and `.vsix` packaging requires `@vscode/vsce` (not installed by default).
- Vim / Neovim support is deferred as a lightweight future option once this VS Code extension sees user feedback.
