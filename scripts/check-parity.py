"""Native CLI vs WASM playground worker parity runner.
Reuses the existing local browser test workflow (vilok-web website-serve + Playwright).
Run: python scripts/check-parity.py
"""
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import time
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
FIXTURES_PATH = ROOT / "tests" / "parity" / "fixtures.json"
CLI_EXE = ROOT / "target" / "debug" / ("vilok.exe" if os.name == "nt" else "vilok")
WEB_EXE = ROOT / "target" / "debug" / ("vilok-web.exe" if os.name == "nt" else "vilok-web")
PORT = os.environ.get("VILOK_PARITY_PORT", "4188")
BASE = f"http://127.0.0.1:{PORT}"


def run_native(fixture):
    with tempfile.NamedTemporaryFile("w", suffix=".vilok", delete=False, encoding="utf-8") as tmp:
        tmp.write(fixture["source"])
        tmp_path = tmp.name
    try:
        cmd = [str(CLI_EXE), fixture["mode"], tmp_path]
        proc = subprocess.run(
            cmd,
            input=fixture.get("stdin", ""),
            text=True,
            encoding="utf-8",
            capture_output=True,
            timeout=15,
        )
        combined = (proc.stdout + ("\n" + proc.stderr if proc.stderr else "")).strip()
        return {"ok": proc.returncode == 0, "output": combined,
                "stdout": proc.stdout.removesuffix("\n")}
    finally:
        try:
            os.unlink(tmp_path)
        except OSError:
            pass


def run_wasm(page, fixture):
    fr = page.frame_locator(".playground-frame")
    ed = fr.locator("#codeEditor")
    inp = fr.locator("#inputLines")
    term = fr.locator("#terminal")

    ed.fill(fixture["source"])
    inp.fill(fixture.get("stdin", ""))

    selector = "#checkBtn" if fixture["mode"] == "check" else "#runBtn"
    fr.locator(selector).click()
    # Starting a new invocation clears the terminal synchronously; wait for
    # its actual final worker response rather than guessing a sleep interval.
    term.locator(".term-ok, .term-error").first.wait_for(timeout=15000)
    outputs = term.locator(".term-output").all_text_contents()
    return {"ok": term.locator(".term-ok").count() > 0,
            "output": term.inner_text().strip(), "stdout": "\n".join(outputs)}


def check_expectations(fixture, result):
    if result["ok"] != fixture["expected_ok"]:
        return False
    for needle in fixture.get("expected_contains", []):
        if needle not in result["output"]:
            return False
    if any(text in result["output"] for text in fixture.get("expected_absent", [])):
        return False
    return "expected_stdout" not in fixture or result["stdout"] == fixture["expected_stdout"]


def mismatch_record(fixture, native_res, wasm_res):
    record = {
        "fixture": fixture["name"],
        "mode": fixture["mode"],
        "expected_ok": fixture["expected_ok"],
        "expected_contains": fixture.get("expected_contains", []),
        "native": native_res,
        "wasm": wasm_res,
    }
    if "expected_absent" in fixture:
        record["expected_absent"] = fixture["expected_absent"]
    if "expected_stdout" in fixture:
        record["expected_stdout"] = fixture["expected_stdout"]
    return record


def main():
    fixtures = json.loads(FIXTURES_PATH.read_text(encoding="utf-8"))
    for fixture in fixtures:
        if "source_file" in fixture:
            name = fixture["source_file"]
            if pathlib.Path(name).name != name or not name.endswith(".vilok") or "source" in fixture:
                raise ValueError("Expected a single local .vilok source filename")
            fixture["source"] = (FIXTURES_PATH.parent / name).read_text(encoding="utf-8")
    if len(fixtures) < 12:
        raise RuntimeError(f"Expected at least 12 fixtures, found {len(fixtures)}")

    env = dict(os.environ, PORT=PORT)
    srv = subprocess.Popen(
        [str(WEB_EXE), "website-serve"],
        cwd=ROOT,
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
    )
    mismatches = []
    passed = []

    try:
        for _ in range(50):
            try:
                urllib.request.urlopen(BASE, timeout=1).close()
                break
            except Exception:
                time.sleep(0.1)
        else:
            raise RuntimeError("vilok-web server did not become ready")

        from playwright.sync_api import sync_playwright

        with sync_playwright() as p:
            browser = p.chromium.launch(
                channel=os.environ.get("VILOK_BROWSER_CHANNEL", "chrome"),
                headless=True,
            )
            ctx = browser.new_context()
            page = ctx.new_page()
            page.goto(f"{BASE}/playground/?example=quiz")
            page.wait_for_load_state("networkidle")
            fr = page.frame_locator(".playground-frame")
            fr.locator("#engineStatus").get_by_text("Rust/WASM ready").wait_for(timeout=15000)

            for fx in fixtures:
                native_res = run_native(fx)
                wasm_res = run_wasm(page, fx)

                native_match = check_expectations(fx, native_res)
                wasm_match = check_expectations(fx, wasm_res)
                semantic_parity = native_res["ok"] == wasm_res["ok"]

                if native_match and wasm_match and semantic_parity:
                    passed.append(fx["name"])
                else:
                    mismatches.append(mismatch_record(fx, native_res, wasm_res))

            browser.close()
    finally:
        srv.terminate()
        srv.wait(timeout=5)

    summary = {
        "total": len(fixtures),
        "passed_count": len(passed),
        "mismatch_count": len(mismatches),
        "passed": passed,
        "mismatches": mismatches,
    }
    print(json.dumps(summary, indent=2, ensure_ascii=False))
    if mismatches:
        sys.exit(1)


if __name__ == "__main__":
    main()
