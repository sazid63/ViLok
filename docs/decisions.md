# Decisions

## How to use this file

- Read this file before any design or build work.
- Only Sajid settles an open question. Do not record a suggestion or an assumption as a decision.
- When Sajid makes a decision, add it under "Decided" using the entry template, and remove or narrow the matching open question.
- If Sajid changes a decision, add a new entry that says which earlier one it replaces.

## Decided

Sajid made the original 20 decisions on 2026-12-25. The write-up is at https://claude.ai/artifact/WsA1VVN2fan8WhqcLJUar9

### What it is for

- **Who writes it:** AI and beginners, equally. Every feature must be easy to read and easy to type.
- **What people build first:** scripts that automate chores and desktop apps with windows. Web apps and games are not included for now.
- **Version 1 scope:** scripts plus very simple windows with text, input boxes and buttons.
- **Main reason to pick ViLok over AI-written Python:** "You can read what AI wrote". Clarity wins, so a powerful but hard-to-read feature stays out.

### How the language looks

- **Wording:** the grammar is strict, with one exact way to say each thing. Errors suggest the right wording.
- **Blocks:** they end with closing words (`end if`, `end for`), not with spacing alone or curly brackets.
- **Storing values:** `set price to 20`, changed with `set price to price + 5`. Lines start with a verb, and `is` only checks.
- **Text and numbers:** a program says what it expects (`ask for a number`), ViLok asks again on bad input, and mixing text and numbers is an error.
- **When a step fails mid-run:** ViLok stops and explains in plain English what failed, what was already done and how to fix it. A program can opt in to skipping failures.

### How it keeps people safe

- **What "secure" means:** a program lists the files, sites and secrets it needs in plain English, and ViLok blocks everything else.
- **Permission prompts:** one approval screen before the first run, plus a second check before risky steps (deleting, overwriting, sending files out).
- **Many risky steps in one run:** ViLok asks each time, and the person can answer yes, no, or yes to all for this run.
- **Broad permissions:** "everywhere" is allowed, but with a loud red warning, and the person must type yes.
- **Who can add add-ons:** other people's add-ons are allowed only from a small list that Sajid has reviewed and approved.
- **What add-ons are written in:** only ViLok, so the same permission checks apply to them.

### How it works

- **Engine:** ViLok has its own engine (an interpreter, the program that reads and runs ViLok code), shipped as one download for Windows, macOS and Linux. Every file or internet request goes through its permission check.
- **Engine language:** Rust. ViLok stays its own language and users never see Rust.
- **Running programs in version 1:** from the terminal with any editor (`vilok run tidy.vilok` was the example). There is no ViLok app or VS Code add-on yet.
- **Teaching AI:** AI learns ViLok from a one-page guide plus a check command it can run to find and fix its own mistakes. The language must stay small enough for one page.
- **Licence:** GPL. Others can reuse ViLok, but anyone who gives out a changed version must share its code.

### Sketch program (not final wording)

This sketch shows the decisions together. **The exact wording is not final**, so do not treat it as the specification.

```text
allow reading files in "Downloads"
allow moving files to "Pictures"

set moved to 0
for each file in "Downloads"
    if the file is a picture
        move the file to "Pictures"
        set moved to moved + 1
    end if
end for
show moved
```

### Start with the confirmed set commands

- Date: 2026-12-26
- Decision: Sajid approved building the confirmed subset now, starting with `set price to 20` and `set price to price + 5`.
- Why: These examples already have agreed wording.
- What was ruled out: Treating the rest of the draft as approved. The first build's limits on numbers and names are temporary.

### Interactive scripts, choices and repeats

- Date: 2026-12-26
- Decision: Sajid approved `show "Hello"`, `ask for text as name`, `ask for a number as age`, `if age is 18` with `otherwise` and `end if`, and `repeat 3 times` with `end repeat`.
- Why: Programs should read like plain English and be easy to pick up.
- What was ruled out: No decision was made on the other draft commands.

### GPLv3-or-later licence

- Date: 2026-12-26
- Decision: Use `GPL-3.0-or-later` for the ViLok engine and repository. Programs written by users in ViLok belong entirely to them.
- Why: Strongest patent and anti-tivoization protections for a security-first language, and `or-later` avoids future relicensing deadlocks.
- What was ruled out: GPLv2-only and leaving the GPL version undecided.

### CI packaging artifacts without auto-publishing releases

- Date: 2026-12-26
- Decision: Wire `scripts/package-windows.ps1 -SkipBuild -Verify` (Windows) and `scripts/package-unix.sh --skip-build` (Linux and macOS) into GitHub Actions to upload portable archives and `.sha256` checksums as CI artifacts.
- Why: Validates packaging scripts continuously on real Windows, Linux, and macOS runners without publishing public releases automatically.
- What was ruled out: Auto-publishing public GitHub Releases or creating Git tags from CI.

### Defer Windows file associations and code signing until public release

- Date: 2026-12-26
- Decision: Keep ViLok strictly portable with SHA-256 checksums for now. Defer `.vilok` file associations and Windows code signing until v0.3+ or public releases begin.
- Why: Avoids registry/OS changes and signing overhead while ViLok is still an early preview.
- What was ruled out: Automatic PATH/registry edits in preview packages and paid code-signing certificates before public releases.

## Open questions

- The full list of commands in version 1. A draft exists and is waiting for Sajid's approval: https://claude.ai/artifact/8jsLoR9ZGT3yhFmfWFFcMq
- The exact wording of permissions. A draft exists and is waiting for Sajid's approval.
- How a program describes a window and its buttons. A draft exists and is waiting for Sajid's approval.

## Weak spots to watch

These are Claude's observations, not Sajid's decisions.

- **The terminal may put off beginners.** Sajid wants anyone to pick ViLok up, but version 1 starts in a terminal. It needs a very gentle getting-started guide.
- **Broad access weakens the safety promise.** People may type yes without thinking. The warning should name what could go wrong, not just ask "are you sure".
- **Reviewing add-ons takes Sajid's time.** Every update needs checking too, not just the first version.
- **The GPL could worry users.** The README should say clearly that programs people write in ViLok belong to them.

## Entry template

```markdown
### Short title of the decision

- Date: YYYY-MM-DD
- Decision:
- Why:
- What was ruled out:
```
