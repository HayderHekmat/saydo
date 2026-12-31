# Universal Tablet Protocol (UTP v0.1) — Concept, Architecture & Saydo Integration

## 1. What Is UTP?

The **Universal Tablet Protocol (UTP v0.1)** is a deterministic, bounded, single-frame inter-agent communication protocol designed to replace verbose, unbounded JSON + inline-history payloads in multi-agent LLM workflows.

In conventional multi-agent harnesses, every agent turn serializes natural-language prose alongside full inline file contents and accumulated conversation history. Over $N$ turns with payload size $P$, cumulative context grows quadratically as $O(N^2 P)$, inflating latency, token cost, and drift.

UTP addresses this with four core design pillars:

1. **Uniform 5-Field Frame (`O(|T|)` LL(1) Grammar):** Every message has a fixed, line-prefixed structure that can be parsed, validated, and canonicalized deterministically in linear time with **zero LLM calls**.
2. **Pass-by-Reference Context Management (`R:`):** Large files and tool outputs are stored once in a local reference store (`#f1`, `#r1`, `#t041`) and referenced by 1-indexed inclusive line slices (`#f1[10..42]`). Context scaling drops from $O(N^2 P)$ to $O(N \alpha P)$, where $\alpha \in (0, 1]$ is the targeted slice fraction.
3. **Sexagesimal (Base-60) Resource Partitioning (`B:`):** Token quotas (`Q`) and priorities (`PRI`) are expressed as exact sixtieths (`01..60/60`). Because 60 is cleanly divisible by 2, 3, 4, 5, 6, 10, 12, 15, 20, and 30, session token pools partition without floating-point drift using exact integer math:
   $$\text{max\_tokens} = \left\lfloor \frac{\text{pool} \times Q}{60} \right\rfloor$$
4. **`STS-360` Cryptographic Hash-Chain Sealing (`S:`):** Every canonical tablet is chained to the previous seal via `SHAKE256` squeezing 45 bytes (360 bits), encoded in an unambiguous 60-character ASCII alphabet:
   - **`seal_360` (61 Base-60 chars):** Full 360-bit tamper-evident seal stored in the ledger.
   - **`handle_60` (11 Base-60 chars):** Context-safe 60-bit prefix (`digest[0] & 0x0F` + `digest[1..8]`) embedded directly in the tablet's `SIG:` field.

---

## 2. How UTP Works

### 2.1 The 5-Field Uniform Frame (UTP v0.2 with Epistemic Stance)

Every UTP v0.2 tablet follows this exact LL(1) line-prefixed grammar:

<!-- utp-example: grammar -->
```text
T#<id>
H: <FROM>-><TO> OP:<00..59>
B: Q:<01..60>/60 PRI:<01..60>/60
R: <#ref1 #ref2[start..end] | NONE>
P:
  1. <@ | ~#<ref> | ?> <UPPER_VERB> [args]
  2. <@ | ~#<ref> | ?> <UPPER_VERB> [args]
S: <check_1> + <check_2> [SIG:<11-char-handle>]
```

| Field | Purpose | Validation Rules |
|---|---|---|
| `T#` | Tablet identifier | Non-empty ASCII alphanumeric / `_` `-` `.` (no whitespace) |
| `H:` | Routing & operation | Roles in `{P, C, R, T, V, X}` (Planner, Coder, Reviewer, Tester, Video/Media, Proxy); `OP` in `00..=59` |
| `B:` | Sexagesimal budget | `Q` and `PRI` in `01..=60` over `/60` |
| `R:` | Pass-by-Reference pointers | `NONE` or space-separated `#id` / `#id[start..end]` with `start >= 1` and `end >= start` |
| `P:` | Assertion-aware procedural steps | Sequential `1.`, `2.`, ...; mandatory 1-char epistemic stance (`@` assert, `~#<ref>` attribute to peer/source, `?` open); verbs must be ASCII uppercase + `_` only; at least 1 step |
| `S:` | Verification & seal | At least 1 predicate separated by `+`; optional trailing `SIG:<11-char Base-60 handle>` |

Because `FIRST("@") = {'@'}`, `FIRST("~" ref) = {'~'}`, and `FIRST("?") = {'?'}` are pairwise disjoint, UTP v0.2 preserves strict **LL(1)** 1-byte lookahead for linear-time proxy validation and `CTRL-CFG` constrained decoding. Missing or malformed stance prefixes fail locally with **`OP:51`** (`SCHEMA_ERR`).

Example `OP:42 REQUEST_FIX` review tablet distinguishing peer attribution (`~#T14`) from reviewer commitment (`@`) *(uses illustrative `SIG:3a9Kp2mQ8x1` — example seal, not verifiable)*:

```text
T#15
H: R->C OP:42
B: Q:15/60 PRI:45/60
R: #T14 #f1[20..35]
P:
  1. ~#T14 REPORT_CONFLICT claimed_port=8080
  2. @ VERIFY_SRC #f1[20..35] expected_port=9090
  3. @ PATCH_CODE port=9090
S: LINT + RUN_TEST SIG:3a9Kp2mQ8x1
```

Any grammar or range violation fails deterministically with a typed `UtpError` mapped to **`OP:51`**. Missing references or out-of-bounds line ranges fail deterministically with **`OP:52`**.

### 2.2 Base-60 Alphabet & `STS-360` Chaining

UTP uses 60 visually unambiguous ASCII characters (excluding `0`, `I`, `O`, `l`):

```text
123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz-_
```

Each tablet is sealed against the previous ledger entry starting from `GENESIS_STS360` (61 `'1'` characters):

```text
digest[0..45] = SHAKE256(canonical_unsigned_tablet || "|" || prev_seal)
seal_360      = Base60_BE(digest[0..45], width = 61)
handle_60     = Base60_BE([digest[0] & 0x0F, digest[1..8]], width = 11)
```

Auditing the chain recomputes every entry from `GENESIS_STS360` to the tip. Modifying a single byte in any historical tablet breaks the chain at that sequence number.

### 2.3 Standalone `utp-workspace` Crates

The standalone UTP implementation lives in `utp-workspace/` (Rust 2021, `#![forbid(unsafe_code)]`, zero external runtime servers):

- **`utp-core`** (`utp-workspace/utp-core/`) — `O(|T|)` LL(1) parser, canonicalizer, Base-60 codec, `STS-360` sealing, and `proptest` round-trip/exactness/avalanche tests.
- **`utp-proxy`** (`utp-workspace/utp-proxy/`) — Single-binary Axum HTTP/LLM proxy (`127.0.0.1:8060`) backed by bundled SQLite (`utp_ledger.db`) with an embedded matte-obsidian UI, `/api/refs`, `/api/tablet`, `/api/dispatch` (with `max_tokens` enforcement and up to 2 local `OP:51` auto-retries), `/api/ledger`, and `/api/audit`.
- **`utp-bench`** (`utp-workspace/utp-bench/`) — Reproducible CLI benchmark runner comparing 5 baselines/ablations (`B1_JSON_INLINE`, `B2_JSON_MIN`, `UTP_FULL`, `UTP_NO_REF`, `UTP_NO_PROC`) using real `tiktoken-rs` (`o200k_base`) tokenization in `--mode offline` and `--mode live`.

### 2.4 Offline Benchmark Results (`utp-bench --mode offline`)

Measured with `o200k_base` across step counts $N \in \{5, 10, 20, 40\}$ and payload sizes $P \in \{500, 2000, 8000\}$ bytes:

| Mode | Avg Input Tokens | Avg Output Tokens | Avg Total Tokens | Savings vs `B1_JSON_INLINE` |
|---|---:|---:|---:|---:|
| `B1_JSON_INLINE` | 408,029.2 | 3,525.0 | 411,554.2 | 0.00% |
| `B2_JSON_MIN` | 405,100.0 | 1,143.8 | 406,243.8 | 1.29% |
| `UTP_NO_REF` | 399,307.3 | 1,421.5 | 400,728.8 | 2.63% |
| `UTP_NO_PROC` | 9,633.9 | 2,377.9 | 12,011.8 | 97.08% |
| **`UTP_FULL`** | **8,882.3** | **1,626.7** | **10,509.0** | **97.45%** |

At $N=40, P=8000\text{ B}$, `B1_JSON_INLINE` consumes `2,761,298` tokens vs `33,913` tokens for `UTP_FULL` (**81.42x / 98.77%** reduction), with System Prompt amortization breaking even on **Turn 1**.

---

## 3. How UTP Is Integrated into Saydo (`valence`)

UTP is integrated directly into `saydo-ui` as a transparent, opt-in proxy and telemetry layer controlled from Saydo's Settings menu.

### 3.1 Architecture & Request Flow

```mermaid
flowchart LR
    UI["Saydo UI (Team Room / Coder / Settings)"] --> Server["saydo-ui server.rs"]
    Server --> Resolve["AppState::resolve_adapter()"]
    Resolve --> Wrap["UtpProxyAdapter<AnyAdapter>"]
    Wrap -- "utp_proxy_enabled = false" --> Raw["Underlying LLM / CLI Backend"]
    Wrap -- "utp_proxy_enabled = true" --> Bridge["UtpBridge (Pass-by-Ref + STS-360)"]
    Bridge --> Transformed["Compressed ModelRequest"]
    Transformed --> Raw
    Bridge -. "optional mirror" .-> ExtProxy["External utp-proxy (127.0.0.1:8060)"]
    Raw --> Metrics["UtpBridge Telemetry (Without UTP vs With UTP)"]
    Metrics --> UI
```

### 3.2 Key Integration Files

| File | Role in Integration |
|---|---|
| `crates/saydo-ui/Cargo.toml` | Adds `utp-core = { path = "../../utp-workspace/utp-core" }` |
| `crates/saydo-ui/src/utp_bridge.rs` | `UtpBridge` (deduplicated Pass-by-Reference store, `STS-360` ledger & `audit_chain()`, A/B telemetry store) and `UtpProxyAdapter<A>` (`ModelAdapter` wrapper) |
| `crates/saydo-ui/src/state.rs` | Persists `utp_proxy_enabled`, `utp_token_pool`, and `utp_proxy_url` in `CellConfig` (`saydo.json`); attaches `UtpBridge` to `AppState`; wraps resolved adapters in `AnyAdapter::Utp(...)` inside `resolve_adapter` |
| `crates/saydo-ui/src/server.rs` | Wires UTP fields into `POST /api/config` and exposes `/api/utp/metrics`, `/api/utp/compare`, and `/api/utp/reset` |
| `crates/saydo-ui/assets/index.html` & `app.js` | Adds **UTP proxy & performance** controls and live **Without UTP vs With UTP** comparison table under **Settings → Behavior** |

### 3.3 Behavior When Disabled vs Enabled

- **When `UTP v0.1 proxy` is Off (default):**
  - `UtpProxyAdapter` passes every `ModelRequest` straight through to the underlying model backend with **zero modification**.
  - Records real wall-clock latency (`ms`), wire character size, and unmodified provider-reported `input_tokens` / `output_tokens` into the **Without UTP** baseline bucket.
- **When `UTP v0.1 proxy` is On:**
  - Large/repeated history messages and tool outputs (`>= 240` chars) are deduplicated and stored in `UtpBridge`'s Pass-by-Reference store (`#r1`, `#r2`, ...), replaced on the wire by compact `[UTP_REF #rN[1..K]]` slice references.
  - A canonical UTP v0.1 tablet is constructed, validated via `utp_core::parse_tablet`, sealed with `utp_core::compute_sts360`, and appended to the `STS-360` hash chain.
  - If **External UTP proxy URL** is set (e.g., `http://127.0.0.1:8060`), new refs and sealed tablets are also mirrored asynchronously to the standalone `utp-proxy` SQLite ledger.
  - Records real wall-clock latency (`ms`), wire character reduction, exact provider-reported `input_tokens`, and parse + seal overhead (`µs`) into the **With UTP** bucket.

### 3.4 HTTP API Endpoints

- `POST /api/config` — Accepts `utp_proxy_enabled` (`bool`), `utp_token_pool` (`u32`, `60..=2_000_000`), and `utp_proxy_url` (`String`, empty string reverts to built-in).
- `GET /api/utp/metrics` — Returns aggregated `without_utp` vs `with_utp` stats, wire reduction %, input token reduction %, latency delta (ms), `STS-360` chain audit status, registered ref count, and recent measurements.
- `POST /api/utp/compare` — Executes a side-by-side A/B comparison on the same multi-turn context payload (once without UTP, once with UTP) and returns the measured delta plus updated metrics.
- `POST /api/utp/reset` — Clears recorded comparison measurements to start a fresh A/B test session.

---

## 4. How to Enable & Measure in Saydo

1. Launch Saydo:
   ```powershell
   cargo run -p saydo-cli -- ui
   ```
2. Open **Settings → Behavior → UTP proxy & performance**.
3. Click **Clear measurements**, leave **UTP v0.1 proxy** **Off**, and run a multi-turn task (such as reading and analyzing several files in the workspace).
4. Toggle **UTP v0.1 proxy** **On**, start a fresh chat, and run the same task.
5. Return to **Settings → Behavior** to inspect the live comparison table (**Measured runs**, **Avg wire chars**, **Avg input tokens**, **Avg latency**, **Parse & seal µs**, and **STS-360 chain** verification).
