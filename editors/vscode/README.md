# ViLok for VS Code, Antigravity, and Cursor (Experimental)

Optional, declarative editor support for `.vilok` files.

## What is included

- **Language recognition:** Registers `.vilok` files as `vilok` on Windows, macOS, and Linux.
- **Syntax highlighting (approved 0.3 subset):** TextMate grammar (`syntaxes/vilok.tmLanguage.json`) for whole-line `note` comments, `set`/`show`/`ask`, `if`/`otherwise`/`end if`, `repeat`/`end repeat`, all six `is` comparison phrases, `and`/`or`, `with`, spaced `+`/`-`/`*`, signed whole numbers, and lowercase `snake_case` names (including `a`). Strings take precedence over keywords. It does not add supported 0.3 scopes for later features such as lists, decimals, text operations, tasks, records, or file commands.
- **Keywords inside strings stay text:** String literals are tokenized first and close at `"` or end-of-line, so empty strings (`""`), Unicode text, and incomplete strings do not leak highlighting.
- **12 beginner snippets:** `hello`, `show`, `set`, `change`, `asktext`, `asknum`, `if`, `ifelse`, `repeat`, `counter`, `total`, and `program`.
- **Editing helpers:** Automatic indentation inside `if`/`otherwise`/`repeat` blocks (including multiword comparison phrases), outdenting on `otherwise`/`end if`/`end repeat`, auto-closing double quotes, block folding, and intact lowercase `snake_case` word selection.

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
3. `-3` has a single whole-number scope. The spaced `+`, `-`, and `*` operators are highlighted, along with `with`, all six `is` comparison forms, `and`, and `or`.
4. `show "if repeat end if and or with + - * note"` is a string throughout; `""` is an empty string, and Unicode such as `"नमस्ते café 🌍"` stays inside the string scope.
5. Pressing **Enter** after `if ...`, `repeat ... times`, or `otherwise` indents. `otherwise` and `end if`/`end repeat` outdent. Folding markers appear for `if` and `repeat` blocks, including nested blocks.
6. The intentionally invalid or out-of-scope syntax at the bottom of the fixture stays inside `note` lines. In a separate temporary buffer, type `set Price to 1`, `set bad__name to 1`, `set amount to 3.14`, `set fruits to list of "pear"`, and `task say_hello`. Capitalized/malformed identifiers must not become valid variable scopes; decimal fragments must not become whole numbers, and list/task words must not receive 0.3 keyword scopes. Ordinary commands and quoted strings can still highlight on invalid lines.

Run the checker on the positive fixture and the existing discount example from the repository root:

```sh
cargo run -- check editors/vscode/smoke-0.3.vilok
cargo run -- check examples/discount.vilok
cargo test --locked
```

For a cross-platform JSON syntax check (Python standard library):

```sh
python -c "import json; [json.load(open(p, encoding='utf-8')) for p in ('editors/vscode/syntaxes/vilok.tmLanguage.json', 'editors/vscode/language-configuration.json')]"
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
