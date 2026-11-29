# Sonarr compatibility test

`compat.py` starts the official Sonarr 4 and Sonarr 5 builds (pinned by checksum) with empty data, a private
qBittorrent with DHT off, and drives them through the `yarr` binary: version selection, parameterless reads,
tag and series writes, queue removal semantics in both API generations, series deletion and confirmation of
destructive calls over MCP.

```bash
cargo build --bin yarr
python3 tests/compat/sonarr/compat.py target/debug/yarr   # Linux x64 with qbittorrent-nox
```

It needs outbound access for the Sonarr downloads and series metadata. Run it only on a throw-away machine
such as a CI runner; it uses fixed local ports and deletes what it creates.

To move to a newer Sonarr 5 pre-release: vendor its `src/Sonarr.Api.V5/openapi.json` as
`specs/sonarr_v5.openapi.json`, run `cargo xtask gen-openapi`, and update the URL and checksum in `compat.py`.

## Behaviour that differs between the generations

Confirmed against the real servers, beyond what the specs show:

- Queue removal in v5 requires `removalMethod` and `blocklistMethod`; v3 parameters are refused with HTTP 400,
  nothing is removed. In v3, also on Sonarr 5, `removeFromClient` still defaults to `true`.
- Adding a series in v5 requires `seasonType` (one of the looked-up `seasonTypes`), which the spec does not mark
  as required.
- Blocklisting a download Sonarr did not grab itself: Sonarr 4 accepts it. Sonarr 5 (v3 and v5 API) answers
  HTTP 400 ("no grabbed history") after the torrent was already removed from the client, so check the queue
  and client after a failed removal.
