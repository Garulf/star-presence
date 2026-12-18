# Star Citizen telemetry

Star Citizen SDK
Copyright Cloud Imperium Games

Star Presence uses a read-only subset of the `sc.game.telemetry.v1` protocol from Star Citizen PTU 5.0.205.26720. The field definitions in `telemetry.proto` follow the published PTU snapshot. The file groups the response messages and enums into one schema and omits game actions. The Rust client calls only `TelemetryStream`.

- PTU snapshot by Moonded, <https://github.com/Moonded/Star-Citizen-Telemetry-Proto-Files/blob/main/proto/sc_telemetry_5.0.205.26720.proto>
- Official schema and version information, <https://github.com/cig-oss/starcitizen-sdk/blob/main/SDK_VERSION.md>
- Star Citizen Developer Terms and Licence, [local copy](StarCitizen-Developer-Terms.txt) and <https://github.com/cig-oss/starcitizen-sdk/blob/main/LICENSE>

The developer terms cover RSI materials and integration with Star Citizen. They do not grant rights to unrelated code or artwork. Star Presence is an independent community project. Neither Roberts Space Industries nor Cloud Imperium Games endorses or supports it.
