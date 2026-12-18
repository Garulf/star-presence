# /// script
# requires-python = ">=3.11"
# dependencies = ["grpcio==1.85.4"]
# ///
"""Run on Linux with uv run tests/bridge.py target/debug/star-presence."""

import asyncio
import json
import os
import struct
import sys
import tempfile
from http.client import HTTPConnection
from urllib.parse import urlsplit

import grpc

APP_ID = "123456789012345678"
FRAME = (
    b"\x1a\x13\x12\x11\x12\x0fMISC_Prospector"
    b"\x32\x37\x12\x35\x08\x03\x10\x01\x32\x28"
    b"\x0a\x09\x12\x07Stanton"
    b"\x0a\x0a\x12\x08Crusader"
    b"\x0a\x08\x12\x06Orison"
    b"\x12\x05\x12\x03UEE"
    b"\x4a\x05Pilot\x4a\x02\x08\x03"
)
DEFAULT = {"type": 0, "details": "Piloting MISC Prospector", "state": "Stanton / Crusader / Orison"}
SWAPPED = {"type": 0, "details": "Stanton / Crusader", "state": "Piloting MISC Prospector"}


async def telemetry(request, context):
    assert request == b""
    while True:
        yield FRAME
        await asyncio.sleep(0.25)


async def receive(reader, expected_opcode):
    opcode, length = struct.unpack("<II", await reader.readexactly(8))
    assert opcode == expected_opcode and length <= 65536, (opcode, length)
    return json.loads(await reader.readexactly(length))


async def reply(writer, payload):
    data = json.dumps(payload).encode()
    writer.write(struct.pack("<II", 1, len(data)) + data)
    await writer.drain()


async def connect(peers):
    reader, writer = await peers.get()
    assert await receive(reader, 0) == {"v": 1, "client_id": APP_ID}
    await reply(writer, {"cmd": "DISPATCH", "evt": "READY"})
    return reader, writer


async def expect_activity(peer, pid, activity):
    reader, writer = peer
    message = await receive(reader, 1)
    assert message["cmd"] == "SET_ACTIVITY", message
    assert message["args"] == {"pid": pid, "activity": activity}, message
    await reply(writer, {"cmd": "SET_ACTIVITY", "nonce": message["nonce"]})


def change_layout(url, **settings):
    base = urlsplit(url)
    assert base.hostname == "127.0.0.1"
    body = json.dumps({"app_id": None, "lines": [["location"], ["ship"]], **settings})
    conn = HTTPConnection(base.hostname, base.port, timeout=3)
    try:
        conn.request("PUT", base.path + "config", body, {"Content-Type": "application/json"})
        response = conn.getresponse()
        assert response.status == 204, (response.status, response.read())
    finally:
        conn.close()


async def exercise(binary, root, port, game, peers):
    process = await asyncio.create_subprocess_exec(
        binary, "--no-tray", "--port", str(port), "--app-id", APP_ID,
        env={**os.environ, "XDG_RUNTIME_DIR": root, "XDG_CONFIG_HOME": root},
        stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.STDOUT,
    )
    try:
        while line := await process.stdout.readline():
            if line.startswith(b"Settings: "):
                url = line.decode().split(maxsplit=1)[1].strip()
                break
        else:
            raise AssertionError(f"Exited before printing settings URL: {await process.wait()}")

        first = await connect(peers)
        await expect_activity(first, process.pid, DEFAULT)
        first[1].close()
        await first[1].wait_closed()

        second = await connect(peers)
        await expect_activity(second, process.pid, DEFAULT)
        await asyncio.to_thread(change_layout, url, location_detail="first_two")
        await expect_activity(second, process.pid, SWAPPED)
        await asyncio.to_thread(change_layout, url, location_detail="first")
        await expect_activity(second, process.pid, {**SWAPPED, "details": "Stanton"})
        await asyncio.to_thread(
            change_layout, url, location_detail="first",
            lines=[
                [{"text": "Exploring"}, "location"],
                ["ship", {"text": "with"}, "actor.state.player_name"],
            ],
        )
        await expect_activity(
            second, process.pid,
            {"type": 0, "details": "Exploring Stanton", "state": "Piloting MISC Prospector with Pilot"},
        )
        await asyncio.to_thread(
            change_layout, url, location_detail="first", location_visibility="redact",
            ship_visibility="hide",
        )
        async with asyncio.timeout(3):
            await expect_activity(second, process.pid, {"type": 0, "details": "Location redacted"})
            await asyncio.to_thread(change_layout, url, location_visibility="hide", ship_visibility="hide")
            await expect_activity(second, process.pid, None)
        second[1].close()
        await asyncio.to_thread(change_layout, url, lines=[["ship"], ["location"]])
        restored = await connect(peers)
        await expect_activity(restored, process.pid, DEFAULT)
        await game.stop(0)
        await expect_activity(restored, process.pid, None)
        restored[1].close()
    finally:
        if process.returncode is None:
            process.kill()
        await process.wait()


async def main(binary):
    game = grpc.aio.server()
    handler = grpc.method_handlers_generic_handler(
        "sc.game.telemetry.v1.GameTelemetryService",
        {"TelemetryStream": grpc.unary_stream_rpc_method_handler(telemetry)},
    )
    game.add_generic_rpc_handlers((handler,))
    port = game.add_insecure_port("127.0.0.1:0")
    peers = asyncio.Queue()
    with tempfile.TemporaryDirectory(dir="/tmp") as root:
        discord = await asyncio.start_unix_server(
            lambda r, w: peers.put_nowait((r, w)), f"{root}/discord-ipc-0"
        )
        async with discord, asyncio.timeout(45):
            await game.start()
            try:
                await exercise(binary, root, port, game, peers)
            finally:
                await game.stop(0)
    print("Passed Discord updates, reconnect, location detail, inline text, privacy and clearing.")


if __name__ == "__main__":
    asyncio.run(main(sys.argv[1]))
