#!/usr/bin/env python3
"""Run yarr against real, throw-away Sonarr 4 and Sonarr 5 instances.

Everything is local and empty: the official Sonarr builds (checksum pinned), a
fresh data directory, and a private qBittorrent that never gets real torrents.
Nothing here may be pointed at an existing installation.

Usage: compat.py <path to yarr binary>   (Linux x64, needs qbittorrent-nox)
"""

import hashlib
import json
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

BUILDS = {
    "4": (
        "https://github.com/Sonarr/Sonarr/releases/download/v4.0.20.3014/Sonarr.main.4.0.20.3014.linux-x64.tar.gz",
        "1fc48544b5a3401b2fc3df8d0642c1e6a73a28e41a351169edd9cd8f54770db5",
    ),
    "5": (
        "https://github.com/Sonarr/Sonarr/releases/download/v5.0.0.3041/Sonarr.develop.5.0.0.3041.linux-x64.tar.gz",
        "47761fc84272e66d13bd320bd98da68acca92e1517e35f0656d8e48f144c4c04",
    ),
}
SONARR_PORT, QBIT_PORT, MCP_PORT = 18989, 18080, 18070
API_KEY = "0123456789abcdef0123456789abcdef"
SHOW_TVDB_ID = 121361
RELEASE = "Game.of.Thrones.S01E{:02d}.720p.HDTV.x264-COMPAT"
# Reads that take no required parameter in the spec but that Sonarr rejects without one (the
# filesystem, series and episode ones are called again with parameters below) or that redirect.
NEEDS_PARAMETERS = {
    "get_episode", "get_episodefile", "get_filesystem_mediafiles", "get_filesystem_type", "get_history_series",
    "get_logout", "get_manualimport", "get_rename", "get_series_lookup",
    # v5 only
    "get_history_episode", "get_history_season", "get_login_sso", "get_rename_bulk",
}
failures = []


def check(label, condition, detail=""):
    print(("ok   " if condition else "FAIL ") + label + ("" if condition else f": {str(detail)[:600]}"), flush=True)
    if not condition:
        failures.append(label)
    return condition


def wait_for(what, probe, seconds=90):
    end = time.time() + seconds
    last = None
    while time.time() < end:
        try:
            value = probe()
            if value:
                return value
        except Exception as error:  # noqa: BLE001 - polled until the deadline
            last = error
        time.sleep(1)
    print(f"timed out waiting for {what}: {last}", flush=True)
    return None


def http(url, data=None, headers=None, method=None, timeout=20):
    request = urllib.request.Request(url, data=data, headers=headers or {}, method=method)
    with urllib.request.urlopen(request, timeout=timeout) as response:
        return response.status, dict(response.headers), response.read().decode(errors="replace")


# ── processes ──


def fetch(major, cache):
    target = cache / major
    binary = target / "Sonarr" / "Sonarr"
    if binary.exists():
        return binary
    url, digest = BUILDS[major]
    archive = cache / f"sonarr{major}.tar.gz"
    urllib.request.urlretrieve(url, archive)
    actual = hashlib.sha256(archive.read_bytes()).hexdigest()
    if actual != digest:
        raise SystemExit(f"Sonarr {major} checksum mismatch: {actual}")
    with tarfile.open(archive) as tar:
        tar.extractall(target, filter="tar")
    return binary


def start_qbit(root):
    config = root / "qbit" / "qBittorrent" / "config"
    config.mkdir(parents=True)
    downloads = root / "downloads"
    downloads.mkdir()
    (config / "qBittorrent.conf").write_text(
        "[LegalNotice]\nAccepted=true\n\n"
        "[BitTorrent]\nSession\\DHTEnabled=false\nSession\\LSDEnabled=false\nSession\\PeXEnabled=false\n"
        f"Session\\DefaultSavePath={downloads}\n\n"
        "[Preferences]\nWebUI\\LocalHostAuth=false\nWebUI\\Address=127.0.0.1\n"
        f"WebUI\\Port={QBIT_PORT}\n"
    )
    process = subprocess.Popen(
        ["qbittorrent-nox", f"--profile={root / 'qbit'}", f"--webui-port={QBIT_PORT}"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        stdin=subprocess.DEVNULL,
    )
    if not wait_for("qBittorrent", lambda: qbit("app/version")):
        raise SystemExit("qBittorrent did not start")
    return process


def qbit(path, form=None):
    data = urllib.parse.urlencode(form).encode() if form is not None else None
    _, _, body = http(f"http://127.0.0.1:{QBIT_PORT}/api/v2/{path}", data=data)
    return body or "ok"


def torrents():
    return {t["hash"].lower(): t for t in json.loads(qbit("torrents/info"))}


def start_sonarr(binary, root):
    data = root / "sonarr"
    data.mkdir()
    (data / "config.xml").write_text(
        f"<Config><Port>{SONARR_PORT}</Port><BindAddress>127.0.0.1</BindAddress><ApiKey>{API_KEY}</ApiKey>"
        "<AuthenticationMethod>External</AuthenticationMethod><LaunchBrowser>False</LaunchBrowser>"
        "<UpdateAutomatically>False</UpdateAutomatically><AnalyticsEnabled>False</AnalyticsEnabled></Config>"
    )
    log = open(root / "sonarr.log", "w")
    process = subprocess.Popen([str(binary), "-nobrowser", f"-data={data}"], stdout=log, stderr=log)
    if not wait_for("Sonarr", lambda: http(f"http://127.0.0.1:{SONARR_PORT}/ping")[0] == 200, 120):
        print((root / "sonarr.log").read_text()[-3000:])
        raise SystemExit("Sonarr did not start")
    return process


def stop(process):
    process.terminate()
    try:
        process.wait(20)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait(10)


# ── yarr ──


class Yarr:
    def __init__(self, binary, root, version):
        self.binary = binary
        self.env = {
            **os.environ,
            "YARR_HOME": str(root / "yarr"),
            "YARR_SERVICES": "sonarr",
            "YARR_SONARR_URL": f"http://127.0.0.1:{SONARR_PORT}",
            "YARR_SONARR_API_KEY": API_KEY,
        }
        self.env.pop("YARR_SONARR_API_VERSION", None)
        if version:
            self.env["YARR_SONARR_API_VERSION"] = version

    def run(self, *args):
        done = subprocess.run([self.binary, *args], env=self.env, capture_output=True, text=True, timeout=120)
        if done.returncode != 0:
            return False, (done.stderr or done.stdout).strip()
        try:
            return True, json.loads(done.stdout)
        except json.JSONDecodeError:
            return True, done.stdout

    def op(self, name, **args):
        return self.run("sonarr", "op", name, "--args", json.dumps(args))

    def must(self, name, **args):
        ok, value = self.op(name, **args)
        check(f"op {name}", ok, value)
        return value if ok else None


# ── scenarios ──


def read_sweep(yarr):
    script = (
        "async () => globalThis.__codemodeCatalog.filter(e => e.service === 'sonarr' && e.scope === 'read'"
        " && !e.destructive && e.method.startsWith('get_') && !(e.required_params || []).length).map(e => e.method)"
    )
    ok, out = yarr.run("codemode", "--code", script)
    plain = out.get("result") if ok and isinstance(out, dict) else None
    if not check("catalog lists read operations", bool(plain) and len(plain) > 40, out):
        return
    broken = {}
    for name in sorted(plain):
        success, value = yarr.op(name)
        if not success:
            broken[name] = value.splitlines()[0][:200] if value else ""
    print(f"read sweep: {len(plain) - len(broken)}/{len(plain)} parameterless reads succeeded")
    for name, why in broken.items():
        print(f"     {name}: {why}")
    check("no unexpected read failures", not set(broken) - NEEDS_PARAMETERS, sorted(set(broken) - NEEDS_PARAMETERS))


def tags(yarr):
    created = yarr.must("post_tag", body={"label": "compat"})
    if not created:
        return
    tag = created["id"]
    yarr.must("put_tag_by_id", id=str(tag), body={"id": tag, "label": "compat-renamed"})
    got = yarr.must("get_tag_by_id", id=tag)
    check("tag update is visible", got and got.get("label") == "compat-renamed", got)
    yarr.must("delete_tag_by_id", id=tag)
    left = yarr.must("get_tag")
    check("tag is gone", left == [], left)


def add_series(yarr, root):
    media = root / "media"
    media.mkdir()
    yarr.must("post_rootfolder", body={"path": str(media)})
    found = yarr.must("get_series_lookup", term=f"tvdb:{SHOW_TVDB_ID}")
    profiles = yarr.must("get_qualityprofile")
    if not found or not profiles:
        return None
    body = {
        **found[0],
        "qualityProfileId": profiles[0]["id"],
        "rootFolderPath": str(media),
        "monitored": True,
        "seasonFolder": True,
        "addOptions": {"monitor": "all", "searchForMissingEpisodes": False},
    }
    if "seasonTypes" in found[0]:  # required by v5, although its spec does not say so
        offered = [item.get("type") for item in found[0]["seasonTypes"] or []]
        body["seasonType"] = found[0].get("seasonType") or (offered[0] if offered else "official")
    series = yarr.must("post_series", body=body)
    if not series:
        return None
    episodes = wait_for("episodes", lambda: yarr.op("get_episode", seriesId=series["id"])[1] or None, 120)
    check("series metadata was loaded", isinstance(episodes, list) and len(episodes) > 0, episodes)
    return series


def reads_with_parameters(yarr, api, series, root):
    sid, media = series["id"], str(root / "media")
    episodes = yarr.must("get_episode", seriesId=sid) or [{}]
    calls = [
        ("get_episodefile", {"seriesId": sid}),
        ("get_history_series", {"seriesId": sid}),
        ("get_rename", {"seriesId": sid}),
        ("get_filesystem_mediafiles", {"path": media}),
        ("get_filesystem_type", {"path": media}),
        ("get_manualimport", {"folder": media}),
        ("get_series_by_id", {"id": sid}),
        ("get_episode_by_id", {"id": episodes[0].get("id")}),
    ]
    if api == "v5":
        calls += [
            ("get_history_episode", {"episodeId": episodes[0].get("id")}),
            ("get_history_season", {"seriesId": sid, "seasonNumber": 1}),
            ("get_rename_bulk", {"seriesIds": [sid]}),
        ]
    for name, args in calls:
        yarr.must(name, **args)


def add_download_client(yarr):
    schema = yarr.must("get_downloadclient_schema")
    if not schema:
        return False
    client = next(item for item in schema if item["implementation"] == "QBittorrent")
    values = {"host": "127.0.0.1", "port": QBIT_PORT, "tvCategory": "compat-tv", "tvImportedCategory": "compat-done"}
    for field in client["fields"]:
        if field["name"] in values:
            field["value"] = values[field["name"]]
    client.update({"name": "compat-qbit", "enable": True, "priority": 1})
    return yarr.must("post_downloadclient", body=client) is not None


def queue_item(yarr, number, grab=False):
    """Create a metadata-less magnet download and wait until Sonarr tracks it. With `grab` Sonarr
    adds it itself (release push), otherwise it is put into qBittorrent behind Sonarr's back."""
    digest = hashlib.sha1(f"compat-{number}-{time.time()}".encode()).hexdigest()
    title = RELEASE.format(number)
    # Sonarr refuses a tracker-less magnet while DHT is off; this tracker address goes nowhere.
    magnet = f"magnet:?xt=urn:btih:{digest}&dn={title}&tr=udp%3A%2F%2F127.0.0.1%3A1%2Fannounce"
    if grab:
        ok, value = yarr.op("post_release_push", body={
            "title": title, "magnetUrl": magnet, "downloadUrl": magnet, "protocol": "torrent",
            "publishDate": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "size": 800_000_000})
        added = ok and bool(wait_for("grabbed torrent", lambda: digest in torrents(), 30))
        if not check(f"Sonarr grabs pushed release {number}", added, value):
            return digest, None
    else:
        qbit("torrents/add", {"urls": magnet, "category": "compat-tv"})
        wait_for("torrent", lambda: digest in torrents(), 30)

    def find():
        yarr.op("post_command", body={"name": "RefreshMonitoredDownloads"})
        ok, page = yarr.op("get_queue", pageSize=100, includeUnknownSeriesItems=True)
        if not ok:
            return None
        return next((r for r in page["records"] if r.get("downloadId", "").lower() == digest), None)

    record = wait_for("queue item", find, 120)
    check(f"Sonarr tracks queue item {number}", record is not None, "not in queue")
    return digest, record


def gone_from_queue(yarr, item_id):
    def probe():
        ok, page = yarr.op("get_queue", pageSize=100, includeUnknownSeriesItems=True)
        return ok and all(r["id"] != item_id for r in page["records"])

    return bool(wait_for("queue removal", probe, 60))


def blocklist_cases(yarr, major, remove_and_blocklist):
    """Blocklisting a download Sonarr did not grab itself: Sonarr 4 accepts it, Sonarr 5 answers
    with an error, but only after the client removal already happened."""
    digest, record = queue_item(yarr, 6)
    if record:
        ok, value = yarr.op("delete_queue_by_id", id=record["id"], **remove_and_blocklist)
        if major == "4":
            check("blocklisting an item without grab history is accepted", ok, value)
        else:
            check("blocklisting an item without grab history fails", not ok and "grabbed history" in str(value), value)
        removed = bool(wait_for("removal", lambda: digest not in torrents(), 30))
        check("... and the torrent has been removed", removed, digest)
    delete_case(yarr, 5, "remove and blocklist a grabbed release", False, remove_and_blocklist, grab=True)
    page = yarr.must("get_blocklist", pageSize=50)
    check("blocklist has the entry", bool(page and page["records"]), page)


def delete_case(yarr, number, label, expect_present, args, bulk=False, category=None, grab=False):
    digest, record = queue_item(yarr, number, grab)
    if not record:
        return digest
    if bulk:
        ok, value = yarr.op("delete_queue_bulk", body={"ids": [record["id"]]}, **args)
    else:
        ok, value = yarr.op("delete_queue_by_id", id=record["id"], **args)
    if not check(f"{label}: call succeeds", ok, value):
        return digest
    if expect_present:
        time.sleep(3)
        check(f"{label}: torrent stays in the client", digest in torrents(), torrents().keys())
    else:
        check(f"{label}: torrent removed from the client", bool(wait_for("removal", lambda: digest not in torrents(), 30)), digest)
    if category and digest in torrents():
        check(f"{label}: category is {category}", torrents()[digest]["category"] == category, torrents()[digest]["category"])
    check(f"{label}: item left the queue", gone_from_queue(yarr, record["id"]))
    return digest


def queue_v3(yarr, major, has_series):
    delete_case(yarr, 1, "v3 keep", True, {"removeFromClient": False, "blocklist": False})
    delete_case(yarr, 2, "v3 defaults", False, {})
    delete_case(yarr, 3, "v3 change category", True, {"removeFromClient": False, "changeCategory": True}, category="compat-done")
    delete_case(yarr, 4, "v3 bulk remove", False, {"removeFromClient": True, "blocklist": False}, bulk=True)
    if has_series:
        blocklist_cases(yarr, major, {"removeFromClient": True, "blocklist": True, "skipRedownload": True})


def queue_v5(yarr, major, has_series):
    digest, record = queue_item(yarr, 1)
    if record:
        ok, value = yarr.op("delete_queue_by_id", id=record["id"], removeFromClient=False)
        check("v5 rejects the v3 parameter name", not ok, value)
        ok, value = yarr.run("sonarr", "delete", "--path", f"/api/v5/queue/{record['id']}?removeFromClient=false")
        check("Sonarr 5 refuses v3 parameters on the v5 route", not ok and "removalMethod" in str(value), value)
        ok, value = yarr.op("delete_queue_by_id", id=record["id"])
        check("Sonarr 5 refuses a removal without methods", not ok and "removalMethod" in str(value), value)
        time.sleep(3)
        check("refused removals left the torrent alone", digest in torrents(), torrents().keys())
        ok, value = yarr.op("delete_queue_by_id", id=record["id"], removalMethod="ignore", blocklistMethod="doNotBlocklist")
        check("v5 ignore: call succeeds", ok, value)
        time.sleep(3)
        check("v5 ignore: torrent stays in the client", digest in torrents(), torrents().keys())
    keep = {"blocklistMethod": "doNotBlocklist"}
    delete_case(yarr, 2, "v5 remove", False, {"removalMethod": "removeFromClient", **keep})
    delete_case(yarr, 3, "v5 change category", True, {"removalMethod": "changeCategory", **keep}, category="compat-done")
    delete_case(yarr, 4, "v5 bulk remove", False, {"removalMethod": "removeFromClient", **keep}, bulk=True)
    if has_series:
        blocklist_cases(yarr, major, {"removalMethod": "removeFromClient", "blocklistMethod": "blocklistOnly"})


def delete_series(yarr, series):
    folder = Path(series["path"])
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "placeholder.txt").write_text("throw-away")
    yarr.must("delete_series_by_id", id=series["id"], deleteFiles=True)
    check("series folder deleted with deleteFiles", bool(wait_for("folder", lambda: not folder.exists(), 30)), folder)
    left = yarr.must("get_series")
    check("series is gone", left == [], left)


def confirmation(yarr, api):
    """A client that cannot be asked must not get a destructive call through."""
    token = "compat-" + "x" * 32
    env = {
        **yarr.env,
        "YARR_MCP_HOST": "127.0.0.1",
        "YARR_MCP_PORT": str(MCP_PORT),
        "YARR_MCP_AUTH_MODE": "bearer",
        "YARR_MCP_TOKEN": token,
        "YARR_MCP_STATIC_TOKEN_SCOPES": "yarr:read,yarr:write",
        "YARR_MCP_SESSIONS": "true",
    }
    server = subprocess.Popen([yarr.binary, "serve", "mcp"], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    session = {}

    def rpc(body):
        headers = {
            "Authorization": f"Bearer {token}",
            "Content-Type": "application/json",
            "Accept": "application/json, text/event-stream",
            "mcp-protocol-version": "2025-11-25",
            **session,
        }
        try:
            _, answered, text = http(f"http://127.0.0.1:{MCP_PORT}/mcp", json.dumps(body).encode(), headers)
        except urllib.error.HTTPError as error:
            return {}, error.read().decode(errors="replace")
        return answered, text

    try:
        if not check("MCP server starts", bool(wait_for("MCP", lambda: http(f"http://127.0.0.1:{MCP_PORT}/health")[0] == 200, 30))):
            return
        answered, text = rpc({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "compat", "version": "1"}}})
        for key, value in answered.items():
            if key.lower() == "mcp-session-id":
                session["mcp-session-id"] = value
        rpc({"jsonrpc": "2.0", "method": "notifications/initialized"})
        params = '{id: 1, removalMethod: "removeFromClient", blocklistMethod: "doNotBlocklist"}' if api == "v5" else "{id: 1}"
        calls = [
            f"sonarr.delete_queue_by_id({params})",
            "sonarr.delete_series_by_id({id: 1})",
            "sonarr.post_system_shutdown({})",
            f'api.sonarr.delete("/api/{api}/series/1")',
            f'api.sonarr.post("/api/{api}/system/shutdown", {{}})',
            f'api.sonarr.post("/api/{api}/command", {{name: "CleanUpRecycleBin"}})',
            f'api.sonarr.post("/api/{api}/./system/shutdown", {{}})',
            f'api.sonarr.post("/api/{api}/system/shut\\ndown", {{}})',
            f'api.sonarr.post("/api/{api}/command", {{Name: "RefreshSeries", name: "CleanUpRecycleBin"}})',
        ]
        for number, call in enumerate(calls, 2):
            _, text = rpc({"jsonrpc": "2.0", "id": number, "method": "tools/call", "params": {
                "name": "yarr", "arguments": {"code": f"async () => await {call}"}}})
            check(f"refused without confirmation: {call}", "elicitation" in text, text)
        check("Sonarr is still running", http(f"http://127.0.0.1:{SONARR_PORT}/ping")[0] == 200)
    finally:
        stop(server)


def scenario(binary, cache, major, setting, api):
    print(f"\n=== Sonarr {major}, YARR_SONARR_API_VERSION={setting or '(unset)'} → expect {api}", flush=True)
    root = Path(tempfile.mkdtemp(prefix="sonarr-compat-"))
    qbittorrent = sonarr = None
    try:
        qbittorrent = start_qbit(root)
        sonarr = start_sonarr(fetch(major, cache), root)
        yarr = Yarr(binary, root, setting)
        ok, status = yarr.run("sonarr", "status")
        check("status reports the right server", ok and str(status.get("version", "")).startswith(major + "."), status)
        only = {"v3": ("get_notification", "get_connection"), "v5": ("get_connection", "get_notification")}[api]
        ok, value = yarr.op(only[0])
        check(f"{only[0]} works", ok, value)
        ok, value = yarr.op(only[1])
        check(f"{only[1]} is not offered", not ok and "unknown or unsupported" in str(value), value)
        read_sweep(yarr)
        tags(yarr)
        series = add_series(yarr, root)
        if series:
            reads_with_parameters(yarr, api, series, root)
        if add_download_client(yarr):
            if api == "v5":
                queue_v5(yarr, major, series is not None)
            else:
                queue_v3(yarr, major, series is not None)
        if series:
            delete_series(yarr, series)
        confirmation(yarr, api)
    finally:
        for process in (sonarr, qbittorrent):
            if process:
                stop(process)
        shutil.rmtree(root, ignore_errors=True)


def mismatch(binary, cache):
    print("\n=== Sonarr 4 with v5 forced: must fail loudly", flush=True)
    root = Path(tempfile.mkdtemp(prefix="sonarr-compat-"))
    sonarr = start_sonarr(fetch("4", cache), root)
    try:
        yarr = Yarr(binary, root, "v5")
        for call in (("sonarr", "status"), ("sonarr", "op", "get_series", "--args", "{}")):
            ok, value = yarr.run(*call)
            check(f"{' '.join(call[1:3])} fails against Sonarr 4", not ok or "<!doctype html" in str(value).lower(), value)
    finally:
        stop(sonarr)
        shutil.rmtree(root, ignore_errors=True)


def main():
    binary = str(Path(sys.argv[1]).resolve())
    cache = Path(os.environ.get("COMPAT_CACHE", tempfile.gettempdir())) / "sonarr-builds"
    cache.mkdir(parents=True, exist_ok=True)
    for major, setting, api in (("4", None, "v3"), ("4", "auto", "v3"), ("5", None, "v3"), ("5", "v5", "v5"), ("5", "auto", "v5")):
        scenario(binary, cache, major, setting, api)
    mismatch(binary, cache)
    print(f"\n{len(failures)} failed checks")
    for label in failures:
        print("  - " + label)
    sys.exit(1 if failures else 0)


if __name__ == "__main__":
    main()
