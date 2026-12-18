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
        command = [binary, "--dry-run", "--no-tray", "--port", str(reserved.getsockname()[1])]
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


def capture_layout(page, screenshots, name):
    if not screenshots:
        return
    page.locator("h1").click()
    box = page.locator(".layout").bounding_box()
    page.screenshot(
        path=screenshots / name,
        clip={"x": 0, "y": box["y"] - 16, "width": page.viewport_size["width"], "height": box["height"] + 32},
    )


def check_privacy(page, screenshots):
    ship = page.locator("#ship_visibility")
    location = page.locator("#location_visibility")
    details = page.locator("#details")
    state = page.locator("#state")
    expect(page.locator("#source")).to_have_text("Example")
    expect(page.locator("#elapsed")).to_be_visible()
    expect(details).to_have_text("Piloting MISC Prospector")
    expect(state).to_have_text("Stanton / Crusader / Orison")
    ship.select_option("redact")
    page.locator("#location_detail").select_option("first")
    expect(details).to_have_text("Ship redacted")
    expect(state).to_have_text("Stanton")
    capture_layout(page, screenshots, "privacy.png")
    page.locator("#location_detail").select_option("full")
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


def check_inline_text(page):
    first = page.get_by_role("textbox", name="Line 1 text")
    second = page.get_by_role("textbox", name="Line 2 text")
    details = page.locator("#details")
    state = page.locator("#state")
    first.fill("with friends")
    expect(details).to_have_text("Piloting MISC Prospector with friends")
    first.press("Enter")
    page.get_by_role("button", name="Edit text with friends").click()
    first.fill("<b>solo</b>")
    expect(details).to_have_text("Piloting MISC Prospector <b>solo</b>")
    expect(details.locator("b")).to_have_count(0)
    first.press("Escape")
    expect(details).to_have_text("Piloting MISC Prospector with friends")
    second.press("Home")
    second.fill("Flying near")
    expect(state).to_have_text("Flying near Stanton / Crusader / Orison")
    first.click()
    page.get_by_role("button", name="Edit text Flying near").click()
    second.fill("")
    second.press("Enter")
    expect(state).to_have_text("Stanton / Crusader / Orison")
    page.get_by_role("button", name="Remove with friends").click()
    first.fill("   ")
    first.press("Enter")
    expect(page.locator(".literal")).to_have_count(0)
    page.get_by_role("button", name="Remove Ship", exact=True).click()
    first.fill("On patrol")
    expect(details).to_have_text("On patrol")
    first.fill("")
    first.press("Enter")
    page.get_by_role("button", name="CrimeStat", exact=True).click()
    expect(details).to_have_text("0")
    page.locator("#reset").click()
    expect(details).to_have_text("Piloting MISC Prospector")


def check_external_privacy(page):
    endpoint = page.url + "config"
    settings = page.request.get(endpoint).json()["settings"]
    first = page.get_by_role("textbox", name="Line 1 text")
    first.fill("with friends")
    expect(page.locator("#details")).to_have_text("Piloting MISC Prospector with friends")
    hidden = dict(settings, ship_visibility="hide", location_visibility="redact")
    assert page.request.put(endpoint, data=hidden).status == 204
    expect(page.locator("#ship_visibility")).to_have_value("hide")
    expect(page.locator("#location_visibility")).to_have_value("redact")
    expect(first).to_be_focused()
    expect(first).to_have_value("with friends")
    expect(page.locator("#details")).to_have_text("with friends")
    expect(page.locator("#state")).to_have_text("Location redacted")
    first.press("Escape")
    page.locator("#ship_visibility").select_option("show")
    expect(page.locator("#details")).to_have_text("Piloting MISC Prospector")
    assert page.request.put(endpoint, data=dict(hidden, location_visibility="hide")).status == 204
    expect(page.locator("#location_visibility")).to_have_value("hide")
    expect(page.locator("#ship_visibility")).to_have_value("hide")
    expect(page.locator("#activity")).to_be_hidden()
    page.locator("#save").click()
    expect(page.locator("#notice")).to_have_text("Changes saved")
    assert page.request.get(endpoint).json()["settings"]["ship_visibility"] == "hide"

    def change_during_save(route):
        assert page.request.put(endpoint, data=settings).status == 204
        route.continue_()

    page.route("**/config", change_during_save, times=1)
    page.locator("#save").click()
    expect(page.locator("#notice")).to_contain_text("Privacy changed")
    expect(page.locator("#ship_visibility")).to_have_value("show")
    expect(page.locator("#location_visibility")).to_have_value("show")
    expect(page.locator("#details")).to_have_text("Piloting MISC Prospector")


def check_incomplete_location(page):
    endpoint = page.url + "config"
    settings = page.request.get(endpoint).json()["settings"]
    hidden = dict(settings, location_detail="custom", location_text="", location_visibility="hide")
    assert page.request.put(endpoint, data=hidden).status == 204
    tab = page.context.browser.new_page()
    try:
        tab.goto(page.url + "#location-label")
        expect(tab.locator("#location_text")).to_be_focused()
        expect(tab.locator("#empty-preview")).to_have_text("Check your location label")
        assert page.request.get(endpoint).json()["settings"]["location_visibility"] == "hide"
    finally:
        tab.close()
        assert page.request.put(endpoint, data=settings).status == 204
    expect(page.locator("#location_visibility")).to_have_value("show")


def customize_layout(page, screenshots):
    page.get_by_role("button", name="Shields", exact=True).drag_to(page.locator(".drop").first)
    expect(page.locator("#details")).to_have_text("Piloting MISC Prospector · 98%")
    first = page.get_by_role("textbox", name="Line 1 text")
    first.press("ArrowLeft")
    first.fill("with shields at")
    expect(page.locator("#details")).to_have_text("Piloting MISC Prospector with shields at 98%")
    first.press("Escape")
    expect(page.locator("#details")).to_have_text("Piloting MISC Prospector · 98%")
    first.press("End")
    second = page.get_by_role("textbox", name="Line 2 text")
    page.get_by_role("button", name="Line 2", exact=True).click()
    expect(second).to_be_focused()
    second.fill("Exploring")
    second.press("Enter")
    page.locator(".drop .literal").press("ArrowLeft")
    page.locator("#location_detail").select_option("first_two")
    expect(page.locator("#state")).to_have_text("Exploring Stanton / Crusader")
    capture_layout(page, screenshots, "custom-text.png")
    first.fill("remaining")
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
            check_privacy(page, args.screenshots)
            check_inline_text(page)
            check_external_privacy(page)
            check_incomplete_location(page)
            customize_layout(page, args.screenshots)

        with editor(browser, args.binary.resolve(), config_dir) as page:
            expect(page.locator("#theme")).to_have_value("dark")
            expect(page.locator("html")).to_have_css("color-scheme", "dark")
            expect(page.locator("#state")).to_have_text("Exploring Stanton / Crusader")
            expect(page.locator("#details")).to_have_text("Piloting MISC Prospector · 98% remaining")
            page.set_viewport_size({"width": 320, "height": 640})
            expect(page.locator("#theme")).to_be_visible()
            expect(page.locator("#activity")).to_be_visible()
            assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
        browser.close()
    print("Passed theme, privacy, direct typing, pill editing, restart and narrow layout checks.")


if __name__ == "__main__":
    main()
