# /// script
# requires-python = ">=3.11"
# dependencies = ["dbus-fast==5.2.0"]
# ///
"""Run on Linux with uv run tests/tray.py target/release/star-presence."""

import asyncio
import json
import os
import socket
import sys
import tempfile
from contextlib import asynccontextmanager
from http.client import HTTPConnection
from pathlib import Path
from urllib.parse import urlsplit

from dbus_fast import Variant
from dbus_fast.aio import MessageBus
from dbus_fast.annotations import DBusBool, DBusStr
from dbus_fast.constants import MessageFlag, PropertyAccess
from dbus_fast.service import ServiceInterface, dbus_method, dbus_property


class Watcher(ServiceInterface):
    def __init__(self):
        super().__init__("org.kde.StatusNotifierWatcher")
        self.registered = asyncio.get_running_loop().create_future()

    @dbus_method()
    def RegisterStatusNotifierItem(self, service: DBusStr):
        self.registered.set_result(service)

    @dbus_property(access=PropertyAccess.READ)
    def IsStatusNotifierHostRegistered(self) -> DBusBool:
        return True


@asynccontextmanager
async def process(*args, **kwargs):
    child = await asyncio.create_subprocess_exec(*args, **kwargs)
    try:
        yield child
    finally:
        if child.returncode is None:
            child.kill()
        await child.wait()


async def menu_for(bus, service):
    async def interface(path, name):
        schema = await bus.introspect(service, path)
        return bus.get_proxy_object(service, path, schema).get_interface(name)

    item = await interface("/StatusNotifierItem", "org.kde.StatusNotifierItem")
    assert await item.get_title() == "Star Presence"
    assert await item.get_icon_pixmap()
    return await interface(await item.get_menu(), "com.canonical.dbusmenu")


async def layout(menu):
    _, (_, _, children) = await menu.call_get_layout(0, -1, [], unpack_variants=True)
    ids = {}
    checked = {}
    for item_id, props, submenu in children:
        if "label" not in props:
            continue
        label = props["label"]
        ids[label] = item_id
        for sub_id, option, _ in submenu:
            name = option["label"]
            ids[label, name] = sub_id
            if option.get("toggle-state") == 1:
                assert label not in checked, f"Multiple checked options for {label}"
                checked[label] = name
    return ids, checked


def config(url, settings=None):
    conn = HTTPConnection(url.hostname, url.port, timeout=3)
    try:
        path = url.path + "config"
        if settings is None:
            conn.request("GET", path)
            response = conn.getresponse()
            assert response.status == 200, response.status
            return json.load(response)["settings"]
        conn.request("PUT", path, json.dumps(settings), {"Content-Type": "application/json"})
        response = conn.getresponse()
        assert response.status == 204, response.status
    finally:
        conn.close()


async def exercise(app, menu, root):
    line = await app.stderr.readline()
    assert line.startswith(b"Settings: http://127.0.0.1:"), "Settings failed to start"
    url = urlsplit(line.decode().split(maxsplit=1)[1].strip())
    path = Path(root, "star-presence", "settings.json")

    async def expect(ship, location):
        expected = {"Ship": ship, "Location": location}
        for _ in range(100):
            ids, checked = await layout(menu)
            if checked == expected:
                break
            await asyncio.sleep(0.05)
        else:
            raise AssertionError(f"Expected tray selections {expected}, got {checked}")
        settings = config(url)
        assert settings["ship_visibility"] == ship.lower()
        assert settings["location_visibility"] == location.lower()
        if path.exists():
            assert json.loads(path.read_text()) == settings
        return ids

    async def click(key):
        await menu.call_event(ids[key], "clicked", Variant("i", 0), 0)

    ids = await expect("Show", "Show")
    assert "Open settings" in ids
    await click("Redact both")
    ids = await expect("Redact", "Redact")
    await click("Hide both")
    ids = await expect("Hide", "Hide")
    await click(("Ship", "Show"))
    ids = await expect("Show", "Hide")
    await click(("Location", "Redact"))
    ids = await expect("Show", "Redact")
    assert path.exists()

    settings = config(url)
    settings.update(ship_visibility="redact", location_visibility="show", theme="dark")
    config(url, settings)
    ids = await expect("Redact", "Show")
    await click(("Ship", "Hide"))
    ids = await expect("Hide", "Show")
    assert config(url)["theme"] == "dark"
    await menu.call_event(
        ids["Quit"], "clicked", Variant("i", 0), 0, flags=MessageFlag.NO_REPLY_EXPECTED
    )
    assert await app.wait() == 0


async def main(binary, root):
    custom = os.environ.get("STAR_PRESENCE_TEST_DBUS_CONFIG")
    session = f"--config-file={custom}" if custom else "--session"
    async with process(
        "dbus-daemon", session, "--nofork", "--print-address=1", stdout=asyncio.subprocess.PIPE
    ) as daemon:
        address = (await daemon.stdout.readline()).decode().strip()
        assert address, "Private D-Bus failed to start"
        bus = await MessageBus(bus_address=address).connect()
        try:
            watcher = Watcher()
            bus.export("/StatusNotifierWatcher", watcher)
            await bus.request_name(watcher.name)
            env = {**os.environ, "DBUS_SESSION_BUS_ADDRESS": address, "XDG_CONFIG_HOME": root}
            with socket.socket() as reserved:
                reserved.bind(("127.0.0.1", 0))
                port = str(reserved.getsockname()[1])
                async with process(
                    binary, "--dry-run", "--port", port, env=env, stderr=asyncio.subprocess.PIPE
                ) as app:
                    menu = await menu_for(bus, await watcher.registered)
                    await exercise(app, menu, root)
        finally:
            bus.disconnect()
    print("Passed tray registration, privacy menu actions, saved settings, menu refresh and Quit.")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as root:
        asyncio.run(asyncio.wait_for(main(sys.argv[1], root), timeout=25))
