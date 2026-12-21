# Critique A: P01-P05

Reviewer: fresh, read only `frame.md`, `proposals_a.md` and the project docs (README, ROADMAP, ARCHITECTURE, ADRs). Web search was available. Search results were read as result summaries, not as full pages, so every vendor fact below is "as reported in the search result". Searches used generic terms only. Query log and sources are at the end.

Host finding used below. The frame confirms no host that fits a hosted Saydo today:

- Fly.io bills a stopped machine for disk only, but shows Linux guests only, and Saydo is untested on Linux (README 196).
- Orgo sells Windows and bills a stopped machine for disk only, but its resale terms are not confirmed (frame, "Not confirmed").
- one.com sells a Windows VPS with the licence included, billed monthly, prices not rendered. It has no stopped-machine price, so it can serve P02 but not the sleeping machine of P01 and P05.

"Cloned prepared machine" and "stopped when idle" are on the already-considered list, so they are not part of any claim.

## P01: Fixed price per finished task on a machine that sleeps

- **Tractability.** The host breaks first: only Fly.io (Linux) and Orgo (terms unknown) bill a stopped machine for disk only. Second: the seller pays the model, and the ceiling is not a true money ceiling. Cost is counted at the tier's Gemini price, is an estimate for other providers, and a CLI without token counts is counted as zero (README 293). The limit is checked before a call, so the last call can overshoot (ARCHITECTURE 182; ADR 0006, Limits).
- **Safety screen.** The seller's own agent runs the check that decides the seller's revenue. Files changed by a command are not hashed (README 269), so an agent that edits the test to pass leaves no hash trail. A task that runs out of budget still ends with an answer (ADR 0006 item 5), so failed work is delivered free. Loss per task is capped, loss per customer is not. No regulated activity.
- **Prior work.** Components: pay only on success; machine-checkable completion rule; per-task spend ceiling; scale-to-zero host. Novelty risk: general high, specific medium. Pay-per-resolution is standard in support agents. Closest: a code-change product reported to bill only merged changesets. A hosted offer with all four components: not found in the sources examined.
- **Evidence.**
  - Spending limit checked before each model call: supported (README 336).
  - "The ceiling is the largest loss a failed task can cause": contradicted in part (README 293).
  - Receipt shows each command's exit code: supported (README 71, 269).
  - "Named check passed" as a receipt field: unsupported (not found in the docs).
  - Idle customer costs close to nothing: supported for Linux (Orgo 0.0027 USD/h stopped, Fly 0.15 USD/GB); contradicted for Windows (Orgo add-on 15 USD a month per computer).
  - Completion rate under the ceiling: unsupported (the proposal says so).
- **Verdict: fix.** Bill only on a check command that the customer supplies, pinned in the approved plan and run by the harness, not chosen by the agent. The proposal's own test needs no host and no customer, so it is cheap to run first. The live Gemini path is not yet verified end to end (ROADMAP 72), so measure real cost, not the counter.

## P02: Hosted instance with an outside watchdog and an automatic credit

- **Tractability.** The host breaks first: Orgo's terms are unknown and one.com's prices and API were not read. Second: Saydo has no outbound sign of life. "Heartbeat" is the internal once-a-minute Routine scheduler (ADR 0009 item 2). Fixed cost fits on Orgo: one Starter computer plus Windows add-on is 44 USD a month, a Fly shared machine for the watchdog 2.19 USD.
- **Safety screen.** Wrong measurement: a network gap between instance and watchdog looks like a hang, so a healthy instance is restarted mid-task and a credit is paid. A forced restart during a ledger append may leave a half-written record; ADR 0008 (trade-off) says a reader cuts such a record, so the watchdog could cost an audit entry (an inference, not a tested case). The emergency stop cannot reach the heartbeat tick today (ROADMAP 78). A live heartbeat does not show a useful agent. A credit capped at the fee is a contract term, not insurance.
- **Prior work.** Components: dead-man's-switch heartbeat; forced restart to a safe state; service credit without a claim. Novelty risk: general high, specific medium. Heartbeat monitoring is a commodity. Closest (weak, two pages seen only as summaries): a hosted-agent SLA with downtime measured by outside monitoring and tiered credits, and an agent "uptime warranty" with an SDK heartbeat and 10 % credit per hour. Whether those need a claim was not visible; "specific: medium" rests on that gap. The hosting SLAs found do require a claim.
- **Evidence.**
  - Machines can be cloned and restarted through an API: unsupported for any named host.
  - Heartbeat signal to an outside watchdog: not built; listed under Needs, so counted as work (ADR 0009).
  - "Routines resumed" after a restart: contradicted in part; a time that passes while Saydo is down is recorded as Missed and never caught up (ADR 0009 item 4).
  - Host terms allow resale: unsupported (frame, "Not confirmed").
  - A managed dedicated offer exists at 300 USD a month (Rakazo): supported as an offer; demand is not shown.
- **Verdict: fix.** It is a clause of the already-considered managed installation, not an offer of its own. The fix: a gap counts, and triggers a restart and a credit, only when an outside probe of the instance fails as well.

## P03: Token-price first month, then pay per reviewed result

- **Tractability.** The proposal never says where the counter runs. Saydo is a local program with no accounts (README 41, 188); on a self-hosted Apache-2.0 binary the counter can be removed, and a hosted version meets the host problem. The review feature does not match either: REVISE triggers exactly one revision and no second verdict (ADR 0005 item 4), Routine runs get no second opinion (ADR 0009 item 5), and in the team room nobody revises (ADR 0005 item 6).
- **Safety screen.** A quality check becomes the revenue meter: the seller profits from a lenient reviewer, and the customer profits from rejecting good work inside the window. An empty review counts as approval (ADR 0005, Interactions), so a failed reviewer call would bill the customer. The reviewer is "the first advisor on the team" with its own settings (ADR 0005 item 4, README 292), so whoever configures the team configures the bill.
- **Prior work.** Components: low-price first period; second-model review as acceptance rule; customer veto window; per-result price. Novelty risk: general high, specific medium. Closest: "verified resolution" pricing in support products (automatic check plus no further customer request). A forum request for a second model to review output before billing was found; a vendor doing it: not found in the sources examined.
- **Evidence.**
  - Second opinion exists, read-only reviewer, APPROVE or REVISE: supported (ADR 0005 items 3-4).
  - "Revised-then-approved": contradicted (one revision, no re-review).
  - Verdict stored in the receipt: unsupported (not found in the docs).
  - Review adds model cost: supported (one extra Carbon call, ADR 0005).
  - Reviewer approval agrees with customer acceptance: unsupported (the proposal's own test).
- **Verdict: fix.** Make the billing event an action the customer must take to use the result (apply or merge it), and keep the reviewer as a filter only. That removes the conflict of interest. It does not answer where the counter runs: hosted only, so the host problem remains. Consider merging with P01.

## P04: Marketplace image with a token-price first month

- **Tractability.** Fits the cost limit and needs no host contract; the vendor runs nothing. First thing that breaks: seller onboarding for a paid listing (eligible jurisdiction, tax details and a bank account there, as reported for the one marketplace examined). Second: desktop control needs a Windows image (README 196). Saydo already prints a random login token at start (ADR 0008 item 3); missing are a way to hand it to the buyer and the TLS proxy, since remote use is plain HTTP (README 487). Images need patching and buyers expect support: recurring work for one developer.
- **Safety screen.** The image puts a program that runs shell commands and controls a desktop on a public cloud address behind one shared token. A buyer who opens the port without the proxy is exposed. Apache-2.0 lets anyone list the same image: search results show third parties selling repackaged open-source agents with an hourly fee, so the fee has no protection beyond the name.
- **Prior work.** Components: prepared machine image; marketplace-collected hourly software fee; low-price first period. Novelty risk: general high, specific high. "An image in a cloud marketplace" is on the frame's already-considered list, and a free trial on an hourly image is a standard marketplace option (5 to 31 days reported). Closest: third-party marketplace images of open-source coding agents with an hourly fee and a free trial.
- **Evidence.**
  - Provider collects the fee and remits after commission: supported in general (search); the commission rate was not found.
  - Token-price first period allowed: unsupported; free trials are supported, a token price not found in the sources examined.
  - Seller account needs tax details: supported. Needs a registered business: contradicted for the one marketplace examined, where individuals are reported to register.
  - Windows licence fee falls on the buyer: unsupported (not checked).
  - Runs on Linux: unsupported (README 196, frame "Not confirmed").
- **Verdict: drop** as a new idea. It restates an item the team already listed and adds only a trial switch the marketplaces already provide. The one test (time from launch to a working, token-protected UI) is still worth running under the existing marketplace item.

## P05: Pay per working hour of the agent, own model, credit for bad hours

- **Tractability.** The host breaks first, as in P01. Second: the meter. Per-step clocks in receipts are a roadmap item not marked built (ROADMAP 62); ledger entries do carry a timestamp (ADR 0003), so hours would have to be derived from the ledger. A ledger cannot record its own downtime, so "instance was down" needs P02's outside watchdog. The customer's key sits on a machine the seller operates.
- **Safety screen.** Hourly pay rewards a slow agent (the proposal says so) and works against the product's own cost controls. A held command waits for Allow once and does not expire (README 500); it would count as "a turn was running", so the customer pays for its own approval delay. The seller owns the meter and the failure definitions. "The CLI you already pay for" (README 129) must be excluded on a hosted machine (constraint 6).
- **Prior work.** Components: customer's own model key; fee per active agent hour; automatic credit for failed hours. Novelty risk: general high, specific medium. Runtime fees per active session-hour with tokens billed separately, "agent-hours", and task hours that exclude waiting are all reported. The frame's own table shows it too: hosted, own model, metered computer time (Rakazo Standard, MausBot). Credits for failed hours without a claim: not found in the sources examined. Closest: a managed agent runtime billed per active session-hour, model tokens separate.
- **Evidence.**
  - Own key means no token cost for the seller: supported (frame constraint 6, README 198).
  - Hours taken from receipts: unsupported (ROADMAP 62, not marked built).
  - "Loop guard stopped a stuck agent" as a ledger event: unsupported; the docs show tier escalation on repeated calls (ARCHITECTURE 127) and Routines paused after three failures (ADR 0009 item 6).
  - Ledger can classify every hour: unsupported (downtime leaves no entry).
  - Room for margin: unsupported and tight. The proposal sets no rate. A Windows hour costs the seller 0.10 USD on Orgo; MausBot's plans work out at about 0.12 to 0.16 USD per included computer-hour and 0.05 USD per extra hour.
- **Verdict: drop.** The unit is what incumbents already sell, it pays the seller for slowness, and the meter does not exist yet. The one new part, the credit for failed hours, depends on P02's watchdog and belongs there.

## Query log

All queries were run through web search on 2026-12-21, standard mode, with no project details.

- P01: `outcome-based pricing AI agent pay per completed task only when successful coding agent`; `AI agent pay per resolution pricing "per resolution" no charge if unresolved`; `hosted AI agent fixed price per task scale-to-zero machine budget cap per task`; `pay per merged pull request AI coding agent pricing only pay for accepted PRs`
- P02: `SLA automatic service credit without claim proactive credits applied automatically downtime hosting`; `dead man's switch heartbeat monitoring service auto restart instance webhook cron job monitoring`; `managed hosting AI agent external watchdog heartbeat automatic refund uptime guarantee solo founder`
- P03: `AI agent second model reviewer approves work before billing "billed only" approved results pay per accepted output`; `introductory first month 1 dollar then usage-based pricing SaaS trial outcome-based billing customer dispute window` (no relevant result); plus the P01 queries
- P04: `cloud marketplace virtual machine image hourly software fee free trial listing seller requirements commission`; `open source AI agent machine image marketplace listing paid hourly self-hosted agent AMI`; `marketplace seller registration individual sole proprietor eligible countries paid AMI bank account tax requirements Windows AMI paid listing restrictions`
- P05: `AI agent pricing per active hour "bring your own key" hosted agent billed per hour of agent work`; `agent compute unit pricing billed for active work time not idle AI software engineer hourly rate`; `usage-based billing automatic refund failed runs not charged agent platform failed executions credited back`

## Sources (search results, not read in full)

- Outcome and per-resolution pricing: https://www.techtarget.com/enterprise-software/feature/Outcome-based-AI-pricing-hits-a-measurement-problem , https://fin.ai/learn/per-resolution-vs-per-conversation-ai-pricing , https://support.zendesk.com/hc/en-us/articles/9570369117338 , https://sierra.ai/uk/blog/outcome-based-pricing-for-ai-agents
- Merged-only billing for code changes: https://sourcegraph.com/blog/agentic-batch-changes-pricing , https://posthog.com/docs/self-driving/pricing
- SLA credits and heartbeat monitoring: https://kinsta.com/legal/service-level-agreement/ , https://krystal.io/legal/hosting-sla , https://lynox-web.pages.dev/sla , https://agent-sure.pages.dev/ , https://www.openstatus.dev/guides/what-is-a-cron-heartbeat-monitor.md
- Second-model review: https://forum.cursor.com/t/ai-based-quality-control-for-code-outputs/56727 , https://www.mindstudio.ai/blog/llm-as-judge-agent-safety-pattern
- Marketplace images: https://docs.aws.amazon.com/marketplace/latest/userguide/pricing-ami-products.html , https://docs.cloud.google.com/marketplace/docs/partners/vm/select-pricing , https://learn.microsoft.com/en-us/partner-center/marketplace-offers/marketplace-virtual-machines , https://docs.aws.amazon.com/marketplace/latest/userguide/seller-eligibility.html ; the repackaged open-source agent listings were marketplace product pages in the result list, not opened
- Hourly agent billing: https://www.truefoundry.com/blog/claude-managed-agents-pricing , https://docs.k8slens.dev/lens-agents/platform-admin/agent-hour/ , https://learn.microsoft.com/azure/sre-agent/pricing-billing , https://www.warp.dev/articles/ai-agent-platform-idle-time-billing
- Refunds for failed runs: https://university.clay.com/docs/credit-refunds , https://www.atlascloud.ai/docs/billing/refunds
