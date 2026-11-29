#!/usr/bin/env bash
# Boot an image with dummy services and check the behaviour this fork relies on.
# Usage: fork-smoke.sh <image>
set -euo pipefail
image=$1
token=$(openssl rand -hex 32)
name=yarr-smoke-$$
trap 'docker rm -f "$name" >/dev/null 2>&1 || true' EXIT

start() { # extra docker arguments
  docker run -d --name "$name" -p 127.0.0.1:40079:40070 --read-only --tmpfs /tmp --tmpfs /data:uid=1000,gid=1000 \
    -e YARR_MCP_HOST=0.0.0.0 -e YARR_MCP_AUTH_MODE=bearer -e YARR_MCP_TOKEN="$token" \
    -e YARR_MCP_STATIC_TOKEN_SCOPES=yarr:read,yarr:write -e YARR_MCP_SESSIONS=true \
    -e YARR_SERVICES=sonarr -e YARR_SONARR_URL=http://127.0.0.1:1 -e YARR_SONARR_API_KEY=dummy \
    "$@" "$image" serve mcp >/dev/null
  for _ in $(seq 1 30); do curl -fs -o /dev/null http://127.0.0.1:40079/health && break; sleep 1; done
  session=""
}
start

rpc() { # protocol body
  curl -s -m 20 -D /tmp/smoke.h -H "Authorization: Bearer $token" -H "mcp-protocol-version: $1" \
    ${session:+-H "mcp-session-id: $session"} -H 'Content-Type: application/json' \
    -H 'Accept: application/json, text/event-stream' -d "$2" http://127.0.0.1:40079/mcp
}
check() { if [[ "$2" == *"$3"* ]]; then echo "ok   $1"; else echo "FAIL $1: $2" | head -c 600; echo; docker logs "$name" | tail -20; exit 1; fi; }

code=$(curl -s -o /dev/null -w '%{http_code}' -X POST -H 'Content-Type: application/json' -d '{}' http://127.0.0.1:40079/mcp)
check "request without token is rejected" "$code" 401

out=$(rpc 2025-11-25 '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"smoke","version":"1"}}}')
check "initialize negotiates 2025-11-25" "$out" '2025-11-25'
session=$(awk -F': ' 'tolower($1)=="mcp-session-id"{print $2}' /tmp/smoke.h | tr -d '\r')
check "sessions are enabled" "${session:+yes}" yes
rpc 2025-11-25 '{"jsonrpc":"2.0","method":"notifications/initialized"}' >/dev/null
check "tools/list has the yarr tool" "$(rpc 2025-11-25 '{"jsonrpc":"2.0","id":2,"method":"tools/list"}')" '"name":"yarr"'

# A client without elicitation must not be able to run destructive calls.
for call in 'api.sonarr.delete(\"/api/v3/series/1\")' 'api.sonarr.post(\"/api/v3/system/shutdown\", {})' \
            'api.sonarr.post(\"/api/v3/command\", {name: \"CleanUpRecycleBin\"})'; do
  out=$(rpc 2025-11-25 "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"yarr\",\"arguments\":{\"code\":\"async () => await $call\"}}}")
  check "refused without confirmation: ${call//\\/}" "$out" 'elicitation'
done

# Flat mode calls a service tool directly. Padding around a name must not skip the prompt.
docker rm -f "$name" >/dev/null
start -e YARR_MCP_TOOL_MODE=flat
rpc 2025-11-25 '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"smoke","version":"1"}}}' >/dev/null
session=$(awk -F': ' 'tolower($1)=="mcp-session-id"{print $2}' /tmp/smoke.h | tr -d '\r')
rpc 2025-11-25 '{"jsonrpc":"2.0","method":"notifications/initialized"}' >/dev/null
for args in '{"action":"op","op":" delete_series_by_id ","args":{"id":1}}' \
            '{"action":"api_post","path":"/api/v3/system/shutdown "}'; do
  out=$(rpc 2025-11-25 "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{\"name\":\"sonarr\",\"arguments\":$args}}")
  check "flat mode refused without confirmation: $args" "$out" 'not confirmed'
done
