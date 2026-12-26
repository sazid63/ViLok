<p align="center">
  <img src="docs/art/readme-cover.svg" width="900" alt="ViLok: read the program before you run it.">
</p>

# ViLok

ViLok is a programming language for people who want to read what their code does, even if an AI wrote the first draft. A condition looks like `if price is at least 20`. An instruction to print something starts with `show`. You can change either line and ask the checker to read the whole program before it runs.

[**Try it ↓**](#run-your-first-program) · [Language guide](docs/guide.md) · [Playground setup](playground/README.md) · [**Contribute ↓**](#help-build-vilok)

[![Windows, macOS and Linux CI](https://github.com/sazid63/ViLok/actions/workflows/check.yml/badge.svg)](https://github.com/sazid63/ViLok/actions/workflows/check.yml)

**Source preview.** The terminal interpreter is written in Rust. The local browser playground uses the same engine compiled to WebAssembly. There is no published release yet; the package version is still `0.2.0`. You can build it from source on Windows, macOS or Linux.

## Run your first program

Install [Rust](https://rustup.rs/) and Git, then open a terminal:

```sh
git clone https://github.com/sazid63/ViLok.git
cd ViLok
cargo run -- demo
```

The demo is an interactive quiz. To check and run a file instead, try the [decimal example](examples/decimal.vilok):

```sh
cargo run -- check examples/decimal.vilok
cargo run -- run examples/decimal.vilok
```

<p align="center">
  <img src="docs/art/decimal-trace.svg" width="820" alt="In decimal.vilok, a price of 19.99 times three prints Total: 59.97. Dividing by three prints Average: 19.99.">
</p>

Try changing the price from `19.99` to `0.10` and run it again. The total is now `0.3`: ViLok calculates in base ten rather than approximating the price in binary floating point.

### Write one yourself

Save these three lines as `hello.vilok`:

```text
show "What is your name?"
ask for text as name
show "Hello!" with name
```

Run `cargo run -- check hello.vilok`, then `cargo run -- run hello.vilok`. Answer `Sam` and the last line prints `Hello! Sam`. The quotes are the difference between printing the word “name” and printing the answer you just gave.

For a program with two paths, run [discount.vilok](examples/discount.vilok). Enter `60` and `2`: the subtotal clears the threshold and the program takes 10 off. For a loop with input on each pass, try [packing.vilok](examples/packing.vilok).

## What you can write today

| You want to… | Write | Try it |
| --- | --- | --- |
| Store a value or join it to a label | `set price to 20` · `show "Price:" with price` | [First steps](docs/first-steps.md) |
| Ask for input | `ask for text as name` · `ask for a number as price` | [Quiz](examples/quiz.vilok) |
| Calculate with decimals | `set total to price * quantity` · `round average to 2 places` | [Decimal arithmetic](examples/decimal.vilok) |
| Choose a path | `if total is at least 100` … `otherwise` … `end if` | [Discount](examples/discount.vilok) |
| Repeat a block | `repeat 3 times` … `end repeat` | [Practice](examples/practice.vilok) |
| Change a list | `add "apples" to groceries` · `item 1 of groceries` | [Grocery list](examples/list-basics.vilok) |

Names use lowercase letters and underscores. A `note` line is for the reader; ViLok skips it. The [one-page guide](docs/guide.md) covers comparisons, arithmetic, brackets and lists. The [specification](docs/specification.md) gives the exact grammar.

**On main, but experimental:** records, list iteration, yes/no values, optional scalar annotations, numeric helpers, repeat-count expressions and tasks with return values. Their presence in the interpreter doesn't make the wording final. See the [language decisions](docs/decisions.md) and [open design questions](docs/design/decisions-needed.md) before relying on these forms.

## What a program can touch

A script can read the answers you type and write output. It has no command to open a file, contact a website, read your secrets or launch a shell. The **runner**, not the script, reads the program file you select. Don't enter a password at a program's prompt.

The checker examines all paths before the first question. The runner also limits source size, input, output and execution steps. A [permission design](docs/design/permission-language.md) and a [read-only capability prototype](docs/design/read-only-capability-proof.md) live in the repo; neither enables file access in the language. See the [threat model](docs/design/threat-model.md) for the boundary and its limits.

## Choose your next step

- **New to programming?** Start with [first steps](docs/first-steps.md). If an error message doesn't help, look at [troubleshooting](docs/troubleshooting.md).
- **Writing with an AI?** Use the [AI quickstart](docs/ai-quickstart.md) and [generation rules](docs/design/ai-generation-rules.md) so it doesn't invent commands.
- **Prefer an editor or browser?** Try the [VS Code extension](editors/vscode/README.md) or [build the local playground](playground/README.md). The playground takes your answers in the **Input lines** box before you press **Run**.
- **Want a standalone terminal binary?** Use `cargo build --release --locked`. You'll find `vilok` (Windows: `vilok.exe`) in `target/release/`. The [installation guide](docs/installation.md) covers packaging.
- **Curious how it's built?** Explore the [documentation index](docs/README.md), [current state](docs/state.md), [design notes](docs/design/README.md) and [roadmap](docs/design/language-roadmap.md).

## Help build ViLok

You don't need to know Rust to help. Try the quiz, change a question, and tell us the exact line where you got stuck. A short program, the message it printed and what you expected are useful feedback in [Discussions](https://github.com/sazid63/ViLok/discussions).

For a code or docs change, pick an unclaimed [good first issue](https://github.com/sazid63/ViLok/issues?q=is%3Aissue%20is%3Aopen%20label%3A%22good%20first%20issue%22) or a Ready task on the [project board](https://github.com/users/sazid63/projects/2/views/1). Read the [contributor guide](CONTRIBUTING.md), check the latest comments, and describe your plan before starting. Winter of Code Social participants can find the [registration and project forum here](CONTRIBUTING.md#winter-of-code-social-2026). If you use AI assistance, disclose it in your PR and check the diff yourself. Coding assistants should start with [AGENTS.md](AGENTS.md).

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

CI runs on Windows, macOS and Linux. For web changes, also run the [browser checks](CONTRIBUTING.md#browser-checks).

**License:** [GPL-3.0-or-later](LICENSE) for ViLok itself. Programs you write in ViLok belong to you. [Project license decision](docs/decisions.md#project-license).
