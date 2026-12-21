# Critique B: proposals P06-P10

Reviewer: fresh, sceptical, 2026-12-21. Read: `frame.md`, `proposals_b.md`, README (by grep), `docs/ROADMAP.md`, `docs/ARCHITECTURE.md` (by grep), ADR 0002, 0003, 0007, 0008, 0009, 0010. Not read: the catalogue, candidates, scores, ranks, other critiques.

Web search was available. Every query used generic terms only. Web findings are quoted from search-result summaries, not from the pages read in full; treat prices and legal points as leads to check. "Not found" means not found in the sources examined and does not establish novelty.

## P06: Yearly prepay on machines that sleep, with the obligation booked at sale

**Tractability.** First break: the offer rests on Saydo running headless on Linux, which the frame lists as "Not confirmed" and README:196 as untested. Second: a stopped instance runs no Routines. ADR 0009 says the Heartbeat runs only while the server runs and missed runs are not repeated, so idle-stop removes scheduled work; it does not merely "reduce the saving". Idle-stop is also on the frame's already-considered list (Orgo machine, "stopped when idle"), so what is new is a payment term and a bookkeeping rule.

**Safety screen.**
- Wrong measurement: an auto-stop proxy sees inbound requests, not work. A long agent run with the browser tab closed looks idle and is stopped mid-task. The search summaries of one host's own guide say the proxy "looks at inbound traffic" and never sees in-process work.
- Financial: a year's cash from customers of an unproven service, held by one person, is a refund debt if the developer stops. Consumer withdrawal and refund rules were not checked.
- The reserve rule itself is sound and is ordinary deferred-revenue practice.

**Prior work.** Components: annual prepay discount + scale to zero with wake on request + cost reserve booked at sale.
- General idea: novelty risk high. Annual discounts and scale-to-zero are standard; the reserve is contract-liability accounting under another name.
- Specific version: novelty risk high. No single plan combining all three was found in the sources examined, but each part is routine.
- Closest: scale-to-zero app platforms (Koyeb, Laravel Cloud, Azure Container Apps) and payment-processor revenue-recognition tooling for annual prepayments.
- Queries: "annual prepay discount scale-to-zero hosted app instance wake on request pricing"; "annual subscription prepayment deferred revenue contract liability SaaS refund obligation consumer insolvency"; "hosting cost reserve set aside at sale annual prepaid plan solo SaaS founder deferred revenue cash discipline"; "scale to zero autostop proxy kills long-running background job no inbound requests idle detection problem".

**Evidence.**
- Saydo runs headless on Linux: unsupported (frame "Not confirmed"; README:196).
- "Hosts with this billing shape show Linux guests only": contradicted (frame: Orgo bills by the second, charges disk only when stopped, and sells Windows). Wake-on-request on Orgo: unsupported.
- Hosting cost follows active hours: supported for Fly.io and Orgo (frame, billing shape).
- Most prepaid money is never consumed by hosting: unsupported; no usage data, no price and no measured machine size. The frame's always-on range runs from 2.19 to 66 USD a month, so the worst-case reserve can exceed a plan priced like the competitors' 15 USD entry.
- Routines only "reduce the saving": contradicted (ADR 0009).

**Verdict: drop** as an offer. It is a payment term for a hosted plan that is already considered and not yet proven to run. Keep the reserve rule as bookkeeping practice, and keep the Linux headless wake test as an engineering spike for the hosted plan.

## P07: Support subscription where the audit log is the ticket

**Tractability.** Fits best of the five: no hosting, no accounts, no fixed cost, core stays Apache-2.0. First break: demand. No figure for installed organisations exists in the frame or the docs, and a support contract needs customers who already depend on the software. Second: one person cannot guarantee a response time through illness or holidays (the proposal says so).

**Safety screen.**
- The chain claim is overstated. `verify_chain()` recomputes from genesis (ADR 0003), so an excerpt fails today's `ledger verify`; a cut-off tail is undetectable without a separately held head hash; entries are unsigned (ROADMAP:82 open), so the holder can rebuild the chain. The customer has no motive to forge its own ticket, so tamper evidence is decoration here. The real claim is completeness of the record.
- Confidentiality: the Sentinel scrubs registered secrets only (ADR 0002). Code, prompts and file contents travel to the developer, who becomes a processor of customer data and needs a data-processing agreement.
- Liability: a missed "guaranteed" time needs a cap at fees paid.
- Mild perverse incentive: revenue from failures.

**Prior work.** Components: paid response-time tiers from the author + yearly prepay + a verifiable run log as the ticket.
- General idea: novelty risk high. Tiered support for open-source software is the oldest model (MariaDB, Grafana, Icinga); a solo-maintainer file-system project sells guaranteed response times and direct access to its developer.
- Specific version: novelty risk medium. Tamper-evident agent audit trails with export exist (an IETF draft; a tracker project exporting signed "auditor bundles"); using one as the support ticket was not found in the sources examined. Vendor "support bundles" are the same mechanism without the hash chain.
- Closest: the solo-maintainer support contract (mergerfs) plus ordinary diagnostic bundles.
- Queries: "open source paid support subscription support bundle diagnostic bundle response time SLA tiers"; "tamper-evident hash-chained audit log export as support ticket evidence AI agent trace"; "solo maintainer open source paid support contract guaranteed response time annual".

**Evidence.**
- Ledger is hash-chained and verifiable: supported (ADR 0003; README:127, :399).
- An excerpt verifies: unsupported (ADR 0003 verifies from genesis; no excerpt export exists, only `export-sharegpt`, README:400).
- Excerpt holds each model call, tool call, exit code: partly supported (ADR 0003 fields; README:127 receipts).
- Cost in the record: supported only as an estimate, zero for some CLIs (README:293).
- Secrets replaced by placeholders: supported for registered secrets only (ADR 0002).
- Diagnosis from the record alone: unsupported until the proposed test runs.
- Organisations run Saydo: unsupported.

**Verdict: fix.** The one fix: build and sell nothing until one named organisation that already runs the software asks for a support contract; that answers the first break, demand. It is the only proposal of the five that fits every hard constraint at zero fixed cost, and the five-run diagnosis test is cheap and useful regardless. Notes for the terms, not further fixes: a first-response target in working hours instead of a guarantee, a cap on the number of contracts, and no "proves it is unedited" wording until entries are signed.

## P08: Prepaid task wallet with bounded tasks and a borrowed checkout

**Tractability.** First break: the meter. The job object is not built (ROADMAP:81; ADR 0010 part 4, "Macro, deferred") and is scoped to `shell`. Model calls, desktop input and waiting time sit outside it. Second: a balance per customer needs accounts, which the product lacks (frame constraint 3). Third: the borrowed checkout is already considered and its resale terms are "Not confirmed" (frame).

**Safety screen.**
- Wrong measurement: the host bills wall-clock seconds while the machine runs; job accounting gives processor time of shell children. A task that waits on a model costs the vendor money and meters near zero. The proposed test (sum of job accounting against the machine bill) will mismatch by construction.
- Perverse incentive: revenue rises with consumption, and the same object is the cap. A safety limit should not double as the revenue meter (constraint 4 in spirit).
- Regulated activity: a prepaid balance collected and remitted by a third party is a payment-services question. Closed-loop credit for one's own service is often excluded in the EU, with conditions and national limits; the proposal names no licensed party, which constraint 5 requires.
- What happens to a task in flight at zero is not stated.

**Prior work.** Components: prepaid balance with hard stop + per-task OS resource accounting as the meter + a provider-run branded checkout.
- General idea: novelty risk high. Prepaid credit wallets with hard limits are sold by billing vendors (Stripe, Lago, Schematic, Kong); agent sandboxes bill per second on CPU and memory, some on active CPU only.
- Specific version: novelty risk medium. A Windows job object as the billing meter was not found in the sources examined; active-CPU sandbox billing is the same mechanism on Linux.
- Closest: hosted agent sandboxes billed per second of active CPU with prepaid credits (DigitalOcean harness runtime, Novita, E2B).
- Queries: "prepaid credits wallet AI agent platform usage-based billing balance stops at zero top up"; "Windows job object CPU accounting per-task billing metering sandbox QueryInformationJobObject administrator rights required"; "prepaid balance own service e-money regulation limited network exclusion PSD2 SaaS credits wallet third party collects"; "hosted agent sandbox billed per second CPU and memory usage metering cgroup accounting prepaid credits".

**Evidence.**
- Job object around `shell` is on the roadmap: supported (ROADMAP:81), not built.
- Job object needs no administrator rights and reports processor time: partly supported. The accounting fields (user and kernel time, also for ended processes) are confirmed by the vendor documentation summaries. An administrator requirement was not found in the sources examined, which is an absence, not a confirmation; the processor-rate cap was not checked. Not tested here.
- Provider checkout allows resale: unsupported (frame "Not confirmed").
- Job accounting equals what the task cost: contradicted (proposal's own risk 4; frame billing shape is by the second of uptime).
- No payment system to build: contradicted in part; a balance record per customer and accounts are still needed.

**Verdict: drop.** The meter measures the smallest part of cost, and the fix (charge wall-clock hours plus model cost) turns it into the competitors' "computer-hours" plan on an already-considered checkout. Keep the job object as a safety feature only.

## P09: Free on your own computer, paid for agents that work in background windows

**Tractability.** First break: the headline. ADR 0010 states one cursor and one keyboard focus; input is serial under the lease (part 1), and part 5 (deferred, needs research) is about input to windows not in front, not observation. Seeing a covered window does not let several agents act at once, as the proposal's own risk admits. Second: scheduled desktop work is refused today (ADR 0009 item 5: Routines refuse live control; ADR 0010 part 1b: "no background agent controls the desktop today"). A run the user starts and then leaves is not refused. So "works while you are away" on a schedule holds only for non-desktop agents, whose concurrency already ships in the Apache core (`fork_named_workers`).

**Safety screen.**
- Wrong measurement: covered-window capture returns black or partial images for some applications (browser and custom-drawn windows, per the search summaries). An agent acting on a blank or stale image needs the stale-target check, which is not built (ROADMAP, concurrent desktop item 3).
- Exposure: a hosted Windows desktop with input control reachable through one shared token over plain HTTP (ADR 0008) needs a TLS proxy before any customer.
- The cap is artificial: on an always-on machine, cost follows uptime, not the number of awake agents. Since the code is Apache-2.0 and the customer can see the desktop, the cap is a setting, not a boundary.
- Windows licence terms for customer remote access were not checked.

**Prior work.** Components: free local edition limited by uptime + covered-window capture + tiers by concurrent agents.
- General idea: novelty risk high. Free self-hosted with paid always-on cloud is the default open-core shape; concurrency tiers are standard for browser automation (Browserbase, Notte, Cloudflare); a large vendor sells hourly cloud PCs for parallel agents.
- Specific version: novelty risk medium. Covered-window observation as the paid differentiator was not found in the sources examined; the capture call is documented and its failures are well known.
- Closest: cloud PCs for agents billed by the hour (Windows 365 for Agents) and the frame's own competitors.
- Queries: "concurrency-based pricing unlimited agents pay for concurrent sessions browser automation cloud desktop agents plans"; "PrintWindow PW_RENDERFULLCONTENT capture occluded window black image Windows Graphics Capture background window automation"; "AI computer use agent runs in background windows without taking over mouse parallel agents Windows cloud PC pricing".

**Evidence.**
- Several agents work at once through covered windows: contradicted (ADR 0010 parts 1, 2, 5).
- Background-window work is deferred: supported (ADR 0010 part 5; ROADMAP:67).
- The cap follows the cost: contradicted (frame: machine billed by uptime).
- Always-on Windows is the costliest case: supported. Frame table gives 0.10 USD an hour, about 73 USD a month running, or 29 USD plan plus 15 USD add-on, so 44 to 88 USD; the table does not say which basis applies. The like-for-like competitor plans are 99 USD for 800 computer-hours and 300 USD for dedicated hosting, so the margin is thin to moderate, not negative.
- Free edition complete and local: supported (README).

**Verdict: drop.** Without parallel input, what remains is an always-on Windows machine per customer, which is already considered, with a concurrency cap that does not follow cost and cannot be enforced on open code. Run the covered-window capture test as part of the ADR 0010 part 5 spike, not as a business test.

## P10: Prepaid balance for outside services at cost plus a fixed share, on shared cores

**Tractability.** First break: where the vendor's service keys live. On the customer's single-tenant machine the customer is the operator and can read them; the secret firewall hides secrets from the model and the ledger (ADR 0002), not from the host's owner. In a central gateway they need a new multi-tenant service with per-customer identity and a balance, which is accounts by another name (constraint 3), run by one person. Second: Linux headless is unconfirmed (frame; README:196). Third: constraint 6.

**Safety screen.**
- Third-party terms: the search-service terms surfaced (four providers) each forbid resale, sublicensing, proxying or making the service available to third parties. A metered cost-plus pass-through reads as resale.
- Perverse incentive: margin grows with every paid call the agent makes, against the "small, bounded bill" promise (README:106).
- No breaker: the spending limit is checked before model calls only (README:106, :336). Outside calls have no limit today except the balance.
- Margin: comparable gateways charge 3 to 5 percent on credit purchases, or nothing; card fees alone are of that order.
- ADR 0007 describes the bridge as local code under the user's rights with no cost data, so "the natural place" for metering is an assumption.

**Prior work.** Components: prepaid balance + cost-plus pass-through of third-party calls through the vendor's accounts + cheapest shared-core hosting.
- General idea: novelty risk high. Unified billing gateways with a prepaid balance and a percentage fee are common (Cloudflare 5 percent, Mastra 3 percent, Vercel no markup); tool-call billing gateways exist.
- Specific version: novelty risk high. An automation product already bills supported third-party nodes from a prepaid balance through its own provider accounts.
- Closest: that automation product's gateway credits (n8n), and a search router that passes list price through plus a fee on credit purchase.
- Queries: "unified API gateway prepaid credits pass-through provider cost plus fixed percentage fee tools search speech one balance"; "MCP gateway metered billing paid tool calls per-call pricing marketplace agents credits"; "search API terms of service prohibit resale sublicense API access to third parties end users".

**Evidence.**
- Agents use paid outside services (search, data, speech): unsupported. Voice uses the browser's own speech recognition (README:311, :490); no paid search or data service was found in the README and ARCHITECTURE lines examined (two greps, not a full read). Outside tools arrive through MCP servers the operator configures with a token (README:187; ADR 0007).
- Cheapest shared-core hosts sell no Windows: supported (frame: Fly.io Linux only; netcup no licence).
- Shared-core prices: supported (frame table, 2.19 to 17.55 USD).
- Saydo runs headless on Linux: unsupported (frame "Not confirmed").
- Services' terms allow resale: contradicted for the search services examined.
- Spend per customer: unknown (proposal says so).

**Verdict: drop.** The resale terms found forbid the mechanism, the market fee for it is a few percent, and no paid outside service to meter was found in the product docs examined. It also sits next to the already-considered "model credits passed through at the provider's price".

## Sources used (search-result summaries)

- fly.io/docs/blueprints/long-running-tasks; koyeb.com/docs/run-and-scale/scale-to-zero; laravel.com/blog/your-laravel-cloud-stack-now-scales-to-zero; docs.stripe.com/revenue-recognition/methodology
- mariadb.com/services/technical-support-services; grafana.com/support; icinga.com/support; trapexit.github.io/mergerfs/preview/support_contracts; fosshub.com/resources/sustainability/support-contracts; datatracker.ietf.org/doc/html/draft-sharif-agent-audit-trail-06; bernstein.readthedocs.io/en/latest/lineage/tracker-audit; workos.com/blog/ai-agent-trace-tampering-audit-logs
- schematichq.com/blog/credit-based-billing-the-anatomy-of-a-credit-wallet; stripe.com/billing/usage-based-billing; learn.microsoft.com (QueryInformationJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, Job Object Security and Access Rights); eba.europa.eu (Guidelines on the limited network exclusion under PSD2); digitalocean.com/pricing/harness-runtime; novita.ai/docs/guides/sandbox-pricing; e2b.dev/pricing; upstash.com/blog/ai-sandbox-pricing-active-cpu-vs-wall-clock
- docs.browserbase.com/account/billing/plans; notte.cc/pricing; developers.cloudflare.com/browser-run/pricing; microsoft.com/windows-365/agents/compare-plans-pricing; learn.microsoft.com (PrintWindow)
- developers.cloudflare.com/ai-gateway/features/unified-billing; vercel.com/docs/ai-gateway/pricing; mastra.ai/docs/mastra-platform/gateway/usage-and-limits; docs.n8n.io/deploy/use-n8n-cloud/gateway-credits; zuplo.com/blog/charge-agents-for-mcp-tool-calls; api-dashboard.search.brave.com/terms-of-service; tavily.com/policy; microsoft.com/bing/apis/legal; developers.google.com/terms
