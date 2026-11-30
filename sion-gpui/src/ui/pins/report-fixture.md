```
# dalon-kling — Callback Config Regression Report

**Date:** 2026-10-26
**Scope:** `config/dalon-kling/config.json` → `svc.callbacks` generation chain
**Verdict:** The callback block is **missing from the live configuration**. It is not recoverable from any git stash — only from git history and old backups.

---

## 1. Symptom

The live generated file `/srv/dalon/Dalon.meet/config/dalon-kling/config.json` contains:

```json
"svc": {}
```

The deployed runtime value in `/srv/dalon/Dalon.meet/.env` (line 714, `DALON_KLING_CONFIG_BODY`) likewise parses to `"svc": {}`.

Consequences, because `internal/app.go:191` and `internal/service_nats.go:236,257` gate the whole callback path on `config.Svc.Callbacks.Enabled`:

- `CallbackHandler.Start()` returns immediately with `"Callbacks disabled, skipping callback handler"` (`internal/callback_handler.go:52-55`).
- The `dmz_callback` WQ stream and its durable consumers are never created.
- `finalizeCallbackRequest` never runs → the tool returns the raw Kling payload (`task_id`, `status`) instead of an `obs://` URI.
- Runtime confirmation: `docker logs dalonmeet-dalon-kling-1 | grep -i callback` → **no output at all** (container up 9 days).

---

## 2. Root cause

`dalon-kling/scripts/init_env.sh` **regenerates** `$DALON_INFRA_DIR/config/dalon-kling/config.json` from scratch on every `install.sh` run (heredoc at `setup_dalon_kling_config`, lines 92-119 of HEAD). The heredoc emits a hardcoded `"svc": {}`.

Git history of that file:

| Commit | Date | Commit subject | `svc` emitted |
|---|---|---|---|
| `43ea7d5` | 2026-07-21 | Initial generation of dalon-kling (go-nats-bridge v0.1.0) | `{}` |
| `dbc4724` | 2026-07-21 | Customize init_env.sh for callback flow + auth key | ✅ callbacks, hardcoded `https://callback.ara-oman.com/kling` |
| `6845d2b` | 2026-07-22 | fix: complete callback flow — uniqueID mismatch, url field, spec corrections | ✅ callbacks, parametrized `${CALLBACK_FQDN}` |
| **`9621215`** | **2026-07-23** | **feat: one-shot generation — no manual files needed** | ❌ **`{}` — block deleted** |

`9621215` regenerated all of `dalon-kling` from the codegen templates. The generator template that produces `init_env.sh` — `codegen/src/main/resources/go-nats-bridge/init_env.mustache` — has **no callback awareness whatsoever**:

```
grep -i callback codegen/src/main/resources/go-nats-bridge/init_env.mustache
→ 0 matches
```

The `{{#x-has-callbacks}}` gate exists in codegen, but only for **Go sources** (`config.mustache:64-83`, `app.mustache`, `service_nats.mustache`, `callback_*.mustache`, `object_store_helper.mustache`). The `init_env` config emission was never wired to it. `codegen/src/main/resources/go-nats-bridge/init_env.mustache:141` hardcodes `"svc": {}` unconditionally.

**So the loss is structural, not accidental:** any regeneration (`infra generate dalon-kling`) or any `install.sh` run re-empties `svc`. It was patched back by hand on 2026-07-29 (see `/memories` note "dalon-kling Callback + Obfuscation Fix"), and the next generation cycle wiped it again.

---

## 3. Stash audit — negative result

| Repo | Stash | Contains kling callback config? |
|---|---|---|
| `dalon-kling` | `stash@{0}` — WIP on main (`eee4dd1`) | ❌ Only `internal/*.go` + tests, `go.sum`, `docker-compose.yml`, `DEV_README.md`. **No** `scripts/init_env.sh`, no config files. |
| `Dalon.meet` (root) | `stash@{0..4}` | ❌ No `kling` / `init_env` / `callback` paths in any of them. |
| `natsgw` | none | — |
| `nsc` | none | — |

Explicit check: `git stash show --stat stash@{0} | grep -E "scripts/|init_env|config"` in `dalon-kling` → exit 1 (no match). Both `stash@{0}^:scripts/init_env.sh` and `HEAD:scripts/init_env.sh` have `"svc": {}`.

---

## 4. Backup archive audit

Every archive containing `config/dalon-kling/config.json`, classified by whether `svc.callbacks` is populated:

| Archive | `svc.callbacks` |
|---|---|
| `configFolder-backup-20260728-172947.tar.gz` | EMPTY |
| `configFolder-backup-20260728-230202.tar.gz` | EMPTY |
| `configFolder-backup-20260728-232543.tar.gz` | EMPTY |
| `configFolder-backup-20260728-233608.tar.gz` | EMPTY |
| **`configFolder-backup-20260730-224638.tar.gz`** | **✅ CALLBACKS** |
| **`configFolder-backup-20260731-092802.tar.gz`** | **✅ CALLBACKS** |
| **`configFolder-backup-20260731-094857.tar.gz`** | **✅ CALLBACKS** |
| **`configFolder-backup-20260807-110703.tar.gz`** | **✅ CALLBACKS** ← newest good |
| `configFolder-backup-20260819-154159.tar.gz` | EMPTY ← first bad |
| `configFolder-backup-20260819-154625.tar.gz` | EMPTY |
| `configFolder-backup-20260819-154743.tar.gz` | EMPTY |
| `configFolder-backup-20260819-154918.tar.gz` | EMPTY |
| `configFolder-backup-20260819-155233.tar.gz` | EMPTY |
| `configFolder-backup-20260819-160032.tar.gz` | EMPTY |
| `configFolder-backup-20260923-201642.tar.gz` | EMPTY |
| `configFolder-backup-20260924-160153.tar.gz` | EMPTY |

**Windows:** the `20260728` snapshots predate the 2026-07-29 manual patch (still empty). The `20260730 → 20260807` window carries the working config. Between **2026-08-07** and **2026-08-19** the block was lost again, and it has stayed lost through 2026-10-26.

The four good archives are byte-identical in the `svc` block.

---

## 5. The recovered config (authoritative)

Taken from `configFolder-backup-20260807-110703.tar.gz` (and identical in the other three). This is the version that was actually running successfully, and it differs from commit `6845d2b` in two ways worth noting: the subject domain is correct (`api-singapore.klingai.com`, dot present — `6845d2b` had the typo `api-singaporeklingai.com`), and the `base_url` key is absent.

```json
"svc": {
    "callbacks": {
        "enabled": true,
        "callback_base_url": "https://callback.picsou.cloud/kling",
        "callback_stream": "dmz_callback",
        "callback_subjects": [
            "DMZ.natsgw.https.443.POST.api-singapore.klingai.com.path.kling.>",
            "DMZ.natsgw.https.443.POST.reverse_dns_lookup_failed.path.kling.>"
        ],
        "kv_bucket": "dalon_kling_callbacks",
        "kv_ttl_hours": 24,
        "reverse_dns_lookup_failed": true
    }
}
```

### Field mapping against `CallbackConfig` (`dalon-kling/internal/config.go:67-79`)

| JSON key | Go field | Recovered value | Notes |
|---|---|---|---|
| `enabled` | `Enabled` | `true` | Gates everything |
| `callback_base_url` | `CallbackBaseURL` | `https://callback.picsou.cloud/kling` | Injected as `callback_url` into Kling requests |
| `callback_stream` | `CallbackStream` | `dmz_callback` | WQ stream, 24 h MaxAge, created by `CallbackHandler.Start` |
| `callback_subjects` | `CallbackSubjects` | 2 subjects | Must match natsgw's actual publish subjects |
| `kv_bucket` | `KvBucket` | `dalon_kling_callbacks` | KV TTL hours = 24 |
| `kv_ttl_hours` | `KvTTLHours` | `24` | |
| `reverse_dns_lookup_failed` | `ReverseDNSLookupFailed` | `true` | |
| `api_key` | `ApiKey` | *(absent)* | `omitempty`; resolved via the KV auth bucket instead |
| `base_url` | `BaseURL` | *(absent)* | Dropped in the backup build; `6845d2b` had `https://api-singapore.klingai.com` |

---

## 6. Infrastructure prerequisites — all still in place

The config loss is isolated to the config file; the surrounding plumbing was verified intact:

| Component | Evidence |
|---|---|
| `CALLBACK_FQDN` | `/srv/dalon/Dalon.meet/.env:374` → `callback.picsou.cloud` |
| natsgw path allow-list | `natsgw/pkg/httpserver/api_default.go:19` → `ALLOWED_PATHS = []string{"paypal", "kling"}` |
| natsgw subject format | `api_default.go:242` → `natsgw.<proto>.<port>.<method>.<domain>.path<path with / → .>` — confirms both `POST.api-singapore.klingai.com.path.kling.>` and the `reverse_dns_lookup_failed` fallback variants |
| Reverse proxy | `reverse_proxy/install.sh:1182+` writes the `${CALLBACK_FQDN}.conf` vhost |
| Kling binary | `gitea.osef.cloud/dalon/dalon-kling:0.1.0`, container `dalonmeet-dalon-kling-1` up |

Note on the `reverse_dns_lookup_failed` subject: it is not cosmetic. `api_default.go:133-155` falls back to the literal hostname `reverse_dns_lookup_failed` whenever `net.LookupAddr` fails, and only permits that fallback for paths in `ALLOWED_PATHS`. Without the second subject, those callbacks land on a subject no consumer watches and are silently lost.

---

## 7. Fix plan

### 7.1 Stop the bleeding (permanent — codegen)

Add an `{{#x-has-callbacks}}`-gated `svc.callbacks` block to `codegen/src/main/resources/go-nats-bridge/init_env.mustache` (currently `"svc": {}` at line 141). Values must be template-driven from context, not literal: `${CALLBACK_FQDN}` for the base URL, and the callback subjects derived from the spec's `x-has-callbacks` host.

Then rebuild and re-emit:

```bash
cd /srv/dalon/Dalon.meet/codegen && sudo rm -rf target && mvn -q package -DskipTests
infra generate dalon-kling
```

Also apply the same gate to `go-nats-custom/init_env.mustache:141` — it is a copy with the identical hardcoded `"svc": {}`.

### 7.2 Restore the live config now (without waiting for codegen)

Three places must agree, since the container reads `DALON_KLING_CONFIG_BODY` (env), not the file — the file exists so `init_env.sh` can derive the env var.

1. `dalon-kling/scripts/init_env.sh` — replace `"svc": {}` with the block from §5, using `https://${CALLBACK_FQDN}/kling` so it tracks `.env`.
2. `config/dalon-kling/config.json` — write the resolved block (§5 as-is).
3. `.env` line 714 — re-emit `DALON_KLING_CONFIG_BODY` with the populated `svc` (or re-run `./dalon-kling/scripts/install.sh` after step 1).

Then:

```bash
docker compose -f docker-compose.yml -f dalon-kling/docker-compose.yml up -d dalon-kling
sudo docker logs dalonmeet-dalon-kling-1 2>&1 | grep -i "Callback stream\|Callback consumer"
```

Expected log lines: `Callback stream "dmz_callback" created (subjects=[...])` and two `Callback consumer "dalonKling-callback-<n>" listening on "..."` messages.

### 7.3 Verification

- `docker logs ... | grep -i "Callbacks disabled"` → must be **absent**.
- Call any `*_text_to_video*` tool; the reply must be an `obs://` URI, not a raw `task_id`.
- `nats kv ls dalon_kling_callbacks --context dalon-service-admin` must show the created key.
- Deliver a synthetic callback and confirm the OBS metadata `status` field transitions (`submitted` → `processing` → `succeeded`).

### 7.4 Add a regression guard

`dalon-kling/scripts/install.sh` currently validates nothing about the config body. Add a post-generation assertion in `setup_dalon_kling_config`: if `jq -e '.svc.callbacks.enabled' config/dalon-kling/config.json` fails for a service whose `.to-generate/openapi.json` declares `"x-has-callbacks": true`, abort with a clear error instead of silently deploying `"svc": {}`.

The spec already carries the gate in two places — `dalon-kling/.to-generate/openapi.json:7` and `:2548` both have `"x-has-callbacks": true` — so the check is cheap and self-describing.

---

## 8. Why this keeps recurring

`9621215`'s stated goal was *"one-shot generation — no manual files needed"*. That goal is not yet met for infrastructure config: the generator owns the Go sources, but the `init_env` heredoc it emits is still blind to `x-has-callbacks`. Every `infra generate` cycle therefore converts a correct runtime config into `"svc": {}` — and because `install.sh` re-runs `init_env.sh` unconditionally, the regression re-applies on every deploy, not just on regeneration. Until §7.1 lands, any hand-edit to `config.json` has an expiry date.
```