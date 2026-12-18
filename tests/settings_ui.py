# /// script
# requires-python = ">=3.11"
# dependencies = ["playwright==1.66.1"]
# ///
"""Run on Linux with uv run tests/settings_ui.py target/release/star-presence."""

import argparse
import os
import socket
import subprocess
import sys
import tempfile
from contextlib import contextmanager
from pathlib import Path

from playwright.sync_api import Error, expect, sync_playwright


@contextmanager
def editor(browser, binary, config_dir):
    with socket.socket() as reserved:
        reserved.bind(("127.0.0.1", 0))
        command = [binary, "--dry-run", "--port", str(reserved.getsockname()[1])]
        env = {**os.environ, "XDG_CONFIG_HOME": config_dir}
        with subprocess.Popen(command, env=env, stderr=subprocess.PIPE, text=True) as app:
            try:
                line = app.stderr.readline()
                assert line.startswith("Settings: http://127.0.0.1:"), "Settings failed to start"
                page = browser.new_page(
                    viewport={"width": 1160, "height": 850},
                    device_scale_factor=1.5,
                    color_scheme="light",
                )
                page.set_default_timeout(5000)
                try:
                    page.goto(line.removeprefix("Settings: ").strip())
                except Error:
                    raise RuntimeError("Could not open the local settings page") from None
                expect(page.locator("#activity")).to_be_visible()
                try:
                    yield page
                finally:
                    page.close()
            finally:
                app.terminate()


def check_theme(page, screenshots):
    theme = page.locator("#theme")
    root = page.locator("html")
    backgrounds = {}
    expect(theme).to_have_value("system")
    for scheme, name in (("light", "settings.png"), ("dark", "settings-dark.png")):
        page.emulate_media(color_scheme=scheme)
        expect(root).to_have_css("color-scheme", scheme)
        backgrounds[scheme] = page.evaluate("getComputedStyle(document.body).backgroundColor")
        if screenshots:
            page.screenshot(path=screenshots / name, animations="disabled")
    assert backgrounds["light"] != backgrounds["dark"], "The page background never changed"

    theme.select_option("light")
    expect(root).to_have_css("color-scheme", "light")
    expect(page.locator("body")).to_have_css("background-color", backgrounds["light"])
    page.emulate_media(color_scheme="light")
    theme.select_option("dark")
    expect(root).to_have_css("color-scheme", "dark")
    expect(page.locator("body")).to_have_css("background-color", backgrounds["dark"])


def check_privacy(page):
    ship = page.locator("#ship_visibility")
    location = page.locator("#location_visibility")
    details = page.locator("#details")
    state = page.locator("#state")
    expect(page.locator("#source")).to_have_text("Example")
    expect(page.locator("#elapsed")).to_be_visible()
    expect(details).to_have_text("Piloting MISC Prospector")
    expect(state).to_have_text("Stanton / Crusader / Orison")
    ship.select_option("redact")
    location.select_option("redact")
    for line, text in ((details, "Ship redacted"), (state, "Location redacted")):
        expect(line).to_have_text(text)
        expect(line).to_have_attribute("title", text)

    ship.select_option("hide")
    expect(details).to_have_text("Location redacted")
    expect(state).to_be_empty()
    location.select_option("hide")
    expect(page.locator("#activity")).to_be_hidden()
    expect(page.locator("#elapsed")).to_be_hidden()
    expect(page.locator("#empty-preview")).to_have_text("No activity to share")
    for line in (details, state):
        expect(line).to_be_empty()
        expect(line).to_have_attribute("title", "")
    ship.select_option("show")
    location.select_option("show")


def customize_layout(page):
    page.get_by_role("button", name="Shields", exact=True).drag_to(page.locator(".drop").first)
    expect(page.locator("#details")).to_have_text("Piloting MISC Prospector · Shields 98%")
    page.get_by_role("button", name="Line 2", exact=True).click()
    page.locator("#add-text").click()
    page.locator("#text-input").fill("Exploring")
    page.locator("#apply-text").click()
    page.locator(".drop .literal").press("ArrowLeft")
    page.locator("#location_detail").select_option("first_two")
    expect(page.locator("#state")).to_have_text("Exploring Stanton / Crusader")
    page.locator("#save").click()
    expect(page.locator("#notice")).to_have_text("Changes saved")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--screenshots", type=Path)
    args = parser.parse_args()
    if sys.platform != "linux":
        parser.error("Run on Linux to isolate settings with XDG_CONFIG_HOME.")
    with tempfile.TemporaryDirectory() as config_dir, sync_playwright() as playwright:
        browser = playwright.chromium.launch()
        with editor(browser, args.binary.resolve(), config_dir) as page:
            check_theme(page, args.screenshots)
            check_privacy(page)
            customize_layout(page)

        with editor(browser, args.binary.resolve(), config_dir) as page:
            expect(page.locator("#theme")).to_have_value("dark")
            expect(page.locator("html")).to_have_css("color-scheme", "dark")
            expect(page.locator("#state")).to_have_text("Exploring Stanton / Crusader")
            page.set_viewport_size({"width": 320, "height": 640})
            expect(page.locator("#theme")).to_be_visible()
            expect(page.locator("#activity")).to_be_visible()
            assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
        browser.close()
    print("Passed theme, privacy, pill editing, restart and narrow layout checks.")


if __name__ == "__main__":
    main()
