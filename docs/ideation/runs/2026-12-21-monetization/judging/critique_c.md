# Critique C: proposals P11-P15

Reviewer read `frame.md`, `proposals_c.md`, `README.md` (parts), `docs/ROADMAP.md`, `docs/adr/0003`. Nothing else in the run folder was read.

Web facts below are **search-tool summaries; the pages were not fetched**. Treat prices and terms as leads to confirm. Queries are numbered Q1-Q18 in the log at the end; no project detail was put into any query. "Not found" means not found in the sources examined; it does not establish novelty.

Evidence labels are supported, unsupported or contradicted. A bracket after the label gives the qualifier; "unsupported (not found)" means the files examined do not show it.

---

## P11: Retainer with an entrance gate and timestamped deliveries

**Tractability.** Fits all seven constraints: no accounts, no hosting, fixed cost near zero. First thing that breaks is "a count of hours used from the receipts". Receipts record agent steps, cost and hashes (README 269); per-step clocks are not built (ROADMAP 62), and agent run time is not developer time. Hours need a plain timer. Income is capped by one person's hours, which the proposal admits.

**Safety screen.** Where the agents run is not stated. On the developer's machine, the client's code and secrets leave the client. On the client's machine, access is one shared token over plain HTTP (frame constraint 3). The timestamp can be oversold: it proves a hash existed by a time, not delivery, acceptance or quality. Files changed by a command or MCP tool are not hashed (README 269), so the ledger does not cover the whole delivery. One TSA's agreement limits tokens to "internal business purposes" (Q11), so the service's terms must be read before it goes into a client document.

**Prior work.** Components: hour retainer with lapsing hours; capacity gate; third-party timestamp of a delivery hash.
- Retainers with expiring hours and approved overage are standard (Q1).
- The gate exists as "one active request at a time, pause any time" solo dev subscriptions at 2,500 to 8,000 USD a month (Q17).
- Timestamping commits with RFC 3161 or a blockchain anchor exists as open tools (Q12).
- Novelty risk: general **high**, specific **medium** (all three together not found).
- Closest offer: flat-fee one-request-at-a-time developer subscription.

**Evidence.**
- Client cannot check what was delivered and when: unsupported. The client's own git host already timestamps pushes.
- Hours from receipts: contradicted (ROADMAP 62, README 269).
- Ledger has a head hash and a verifier: supported (ADR 0003 lines 11-12, README 399).
- Free or cheap public TSA: supported (availability only, Q11: one free service with no stated terms, one free tier of 10,000 a year, several former free endpoints closed; terms unread).
- Ledger covers the delivery: contradicted (for files changed by a command or MCP tool, README 269).

**Verdict: fix.** The offer is an ordinary productized retainer; the timestamp is a free trust garnish, not what is paid for. The proposal's one test checks the trivial part and cannot show whether anyone pays. Fix: replace the test with pre-selling one retainer slot.

---

## P12: Shared-savings automation with a timestamped baseline and counted hand-offs

**Tractability.** Breaks constraint 1 first: every customer needs finding, a baseline protocol, weeks of measuring and a negotiated contract, all by one developer, with model cost paid before any income. The measuring instrument is also missing from today's product (see Evidence).

**Safety screen.** Worst of the five.
- Perverse incentive against constraint 4: fewer confirmations means more pay, so the provider gains by widening the allow-list or removing holds. The proposal names this and offers no mechanism against it.
- Reverse incentive: the customer gains by confirming more or handing off more.
- Forgeable billing input: the Allow once card is answered without a token; any local program can press it (README 500).
- Wrong measurement: a count of confirmations is not effort; no clocks exist (ROADMAP 62). A timestamp fixes when the baseline was recorded, not whether it is true ("existence and integrity, not truth", Q5).
- Financial: payment is late and depends on a counterparty who pays less by disputing.

**Prior work.** Components: gainshare contract; third-party-timestamped baseline; escalations excluded from the billable unit.
- Gainshare is established; analysts name baseline and attribution disputes as the main failure and recommend third-party audit (Q3). One cited case pays a vendor 17 % of net savings above baseline (Q3).
- Percentage-of-savings pricing is routine in cloud cost tools, with the same baseline fights (Q13).
- Ledger-recorded baselines exist in energy performance contracting research (Q15).
- Support-agent vendors already exclude escalated cases from billing (Q4, Q7).
- Novelty risk: general **high**, specific **medium** (timestamped baseline plus hand-off count as the residual-effort meter not found).
- Closest offer: per-resolution pricing that does not bill escalated cases.

**Evidence.**
- Agent asks before each side effect: contradicted. Only the shell's `authorize_exec` raises consent; file writes and desktop sequences do not (ROADMAP 65, README 247).
- Agent hands over to a person when unsure: unsupported (not found; the advisor is a model, README 106).
- Hand-offs counted in the log: unsupported (not found).
- Count equals remaining effort: unsupported (ROADMAP 62).
- Timestamp makes the baseline unrewritable: supported (for the time of recording only, not for its accuracy).
- Buyers accept sharing savings: unsupported (Q3, Q7 point the other way: about 4 % of agent vendors price on outcomes; finance officers resist).

**Verdict: drop.** It turns a safety control into the price meter, and that meter is forgeable and does not measure effort. The sales and measuring load per customer is the opposite of what one developer can carry.

---

## P13: Paid attested audit log for organisations

**Tractability.** Small build, near-zero fixed cost. First thing that breaks: the buyer. An organisation with an audit duty meets one shared login token, no accounts and plain HTTP (frame constraint 3), so the log cannot name which person approved what. Second: frame line 32 already lists a paid team edition with "signed ledger, audit export". Only the outside timestamp is new, and it is a few hundred lines anyone can rebuild from the Apache core.

**Safety screen.**
- Evidence value can be overstated. "Without trusting the team that ran them" is contradicted: a log kept in the operator's own trust domain does not remove the operator (Q5). The operator can omit events, run a build that logs less, or replace the log before the first attestation.
- Coverage gap: files changed by a command or MCP tool are not hashed and have no diff (README 269).
- Incentive: a paid integrity tier rewards keeping the free log weaker. Ed25519 signing is on the public roadmap (ROADMAP 82); moving it behind the paywall would strain constraint 2.
- Dependency: a paid feature resting on a free TSA with no stated terms or service level (Q11).
- Constraint 5 is respected only if the bundle is never called an audit opinion.

**Prior work.** Components: hash-chained agent log; open-core organisation add-on; RFC 3161 head-hash attestation.
- An Internet-Draft for agent audit trails specifies hash chaining, head-hash timestamping by a TSA and mappings to SOC 2, ISO 42001 and EU AI Act Article 12 (Q5, Q14).
- An Apache-licensed LLM tool lists tamper-evidence as an Enterprise-only feature, not yet shipped (Q6).
- Other open-core tools gate audit logs or signed logs to paid tiers (Q6).
- Open-source agent "black box" recorders exist (Q14).
- Novelty risk: general **high**, specific **high**.
- Closest offer: Enterprise-tier tamper-evident audit logs on an Apache-2.0 core.

**Evidence.**
- Hash-chained log in the free core: supported (ADR 0003, README 127).
- A later edit breaks the match: supported (ADR 0003 line 12; rotated segments are an open point, line 17).
- Signed entries on the roadmap: supported (ROADMAP 82).
- Buyers have a rule asking for this: unsupported (the proposal says so; Q5 names Article 12, applying from December 2027, as a lead).
- Bundle proves what agents did: contradicted (for command-made file changes, README 269; and for the operator's own omissions, Q5).

**Verdict: drop.** Without the timestamp this is the team edition's "signed ledger, audit export", which frame line 32 lists as already considered. The timestamp is small, copyable from the Apache core and described in a public draft standard, so nothing new is left to test as a separate offer. The five-interview question (which rule demands such evidence) is worth carrying over to the team edition.

---

## P14: Price per finished task with a capped cost and an automatic refund

**Tractability.** Constraint 6 holds with an API key. It fails with a local CLI: that is a consumer plan, and its cost is counted as zero (README 293). First thing that breaks is the claim that the spending limit bounds the seller's loss:
- the limit is counted at Gemini tier prices and is an estimate for other providers (README 293);
- a call cut by Stop is billed but not in the receipt (README 492);
- a crashed fork worker's spend is not counted (README 501).

The cap is therefore an estimate, not a bound. A self-serve version also needs accounts and billing (constraint 3); otherwise it is a service run by hand.

**Safety screen.**
- Gaming the standard: an agent paid on "the check passes" can weaken or delete the check, and the seller operates that agent.
- Moral hazard: the later check lives in the customer's repository, so the customer can make it fail and collect the credit.
- Adverse selection: hardest tasks arrive first (disclosed).
- An agent low on budget still answers with what it has (README 335), so "an answer exists" must never count as finished.
- Regulation: a refund capped at the fee is a warranty. Paying more than the fee, or selling prepaid credits, moves toward insuring a risk or holding customer money (constraint 5).

**Prior work.** Components: price per completed unit; hard cost cap per task; claim-free credit after a later check.
- Per-resolution pricing at about 0.50 to 2 USD is mainstream in support agents (Q7).
- A code-search vendor bills agent changesets only when merged; another charges 15 USD per actionable pull request (Q8).
- A paper proposes escrow until verification plus underwriting for agent tasks (Q9).
- Guarantees found are claim-based (Q9). Claim-free credits exist in a few uptime agreements (Q18).
- Novelty risk: general **high**, specific **medium** (automatic clawback on a later re-check not found as a shipped offer).
- Closest offer: pay-only-when-merged agent changesets.

**Evidence.**
- Limit checked before every model call: supported (README 106, 336).
- Loss bounded by the limit: contradicted (README 293, 492, 501; it holds only for Gemini API calls that end normally).
- Completion standard visible in the receipt: unsupported (not found; README 269 lists model, cost, steps, hashes, exit codes).
- Later re-check on the customer's side: unsupported (not found).
- Vendor pays with its own key: unsupported (the proposal's own assumption; allowed by constraint 6).

**Verdict: fix.** Strongest of the five, and its test is cheap and can run without a customer, but the finish standard is one the seller's own agent can game. Fix: make the finish event the customer's merge within a set period, not the agent's own check. After that fix the offer sits very close to the pay-on-merge offer in Q8 (specific novelty risk then high); what stays distinct is a fixed public price per task type and the delayed credit. A customer can withhold a merge, hence the period. The test must take cost from provider invoices, because receipts understate it.

---

## P15: No result, no fee, with the audit log as the evidence

**Tractability.** Breaks constraint 1 first: intake, case selection, valuing "larger results" and each dispute are the developer's own time, per customer, on private repositories. All model cost is paid before income; that is variable, so constraint 7 holds only on paper. Part (a) repeats P14 without its cap.

**Safety screen.**
- Same gaming risk as P14 and sharper: "failing checks" is the item type most easily finished by weakening the check.
- Pay only on success pushes the vendor to widen the command allow-list to raise the completion rate (pressure on constraint 4).
- Agent dependency upgrades carry real damage risk: a vendor study of about 37,000 recommendations reports nonexistent and vulnerable versions (Q10). A solo vendor needs a liability cap.
- Part (b), a share of a money result, has the baseline and attribution disputes of P12.
- The log is written by the paid party with self-asserted timestamps and no outside anchor (ADR 0003 line 11), so it cannot settle a dispute against its own author.

**Prior work.** Components: fixed fee per completed item; success share on valued results; hash-chained log as evidence.
- Pay-on-merge and per-pull-request agent pricing exist (Q8).
- Outcome-linked engineering contracts usually tie only 10 to 30 % of fees to results (Q16).
- Success-share pricing is routine in cloud cost tools (Q13).
- A "no cure, no pay" offer for agent backlog work was not found (Q10, Q16).
- Novelty risk: general **high**, specific **medium**.
- Closest offer: pay-only-when-merged agent changesets.

**Evidence.**
- Hash-chained log exists and verifies: supported (ADR 0003).
- Log shows which actions produced the result: contradicted (for command-made file changes, which are not hashed, README 269; a diff is capped at 200 lines, README 493).
- Log settles disputes: unsupported (ADR 0003 line 11; Q5: a local chain is tamper-evident only against a stored head).
- Enough items have a machine-checkable standard: unsupported (own assumption).
- Teams will not fund a trial: unsupported.

**Verdict: drop.** Part (a) is P14 minus the cost cap, part (b) imports P12's valuation disputes, and the log adds nothing the pull request and CI result do not already show. Keep its twenty-item intake test as the pilot design for P14.

---

## Query log

1. productized monthly retainer software developer reserved hours unused hours expire capacity limit waitlist
2. RFC 3161 trusted timestamp proof of delivery freelance work deliverables hash free timestamp authority
3. gainsharing shared savings contract automation RPA baseline measurement outcome-based pricing AI agents
4. AI agent pricing per task minus human escalations handoff rate billing human-in-the-loop
5. AI agent audit trail hash chain RFC 3161 timestamp anchoring evidence bundle offline verifier compliance
6. open core enterprise edition audit log export paid feature tamper-evident signed audit logs pricing
7. outcome-based pricing AI agent pay per resolution only when resolved price per completed task
8. AI coding agent pay only for merged pull request pricing no charge if not merged
9. AI agent automatic refund guarantee task failure later check outcome warranty credit back
10. "no cure no pay" software development backlog dependency upgrades success fee AI agents
11. free public RFC 3161 timestamp authority terms of use commercial use rate limit qualified eIDAS timestamp price per timestamp
12. timestamp git commits OpenTimestamps proof of work delivered to client contractor invoice evidence
13. cloud cost optimization percentage of savings fee model pay only share of savings vendor examples disputes baseline
14. AI agent "flight recorder" tamper-proof audit log product signed receipts timestamped compliance startup pricing
15. performance-based automation services contract baseline notarized blockchain timestamp energy savings performance contracting measurement verification
16. results-based software maintenance service fixed price per resolved issue pay on success contingency AI engineering agency
17. flat monthly development subscription one active request at a time pause or cancel anytime unlimited requests
18. automatic SLA service credits applied without customer claim proactive credit uptime breach

Q2 returned only the standard's text. Q1 found no waitlist or gate; Q17 found it under another name.

## Sources (as returned by the search tool; not fetched)

- Q3: https://www.hfsresearch.com/?p=187512 ; https://www.techtarget.com/it-strategy/news/366651390/Outcomes-based-AI-pricing-works-in-theory-but-in-practice ; https://umbrex.com/resources/frameworks/pricing-frameworks/gainshare-risk-share-pricing/
- Q4, Q7: https://www.intercom.com/learning-center/ai-customer-service-agent-pricing-comparison ; https://support.zendesk.com/hc/en-us/articles/9570369117338-About-automated-resolution-tiers ; https://www.techtarget.com/enterprise-software/feature/Outcome-based-AI-pricing-hits-a-measurement-problem
- Q5, Q14: https://datatracker.ietf.org/doc/html/draft-sharif-agent-audit-trail-09 ; https://arxiv.org/pdf/2609.04017 ; https://arxiv.org/pdf/2609.01931
- Q6: https://langwatch.ai/docs/self-hosting/compliance ; https://pompelmi.github.io/pompelmi/enterprise ; https://langfuse.com/docs/audit-logs ; https://graylog.org/open-vs-paid/
- Q8: https://sourcegraph.com/blog/agentic-batch-changes-pricing ; https://posthog.com/docs/self-driving/pricing ; https://cosine.sh/blog/ai-coding-agent-pricing-task-vs-token
- Q9: https://arxiv.org/pdf/2604.03976 ; https://www.richpanel.com/trust/guarantee-terms
- Q10: https://www.sonatype.com/state-of-the-software-supply-chain/2026/ai-agents
- Q11: https://freetsa.org/ ; https://www.identrust.com/sites/default/files/resources/forms_packet_identrust_timestamping_authority_server_170914.09.b_0.pdf ; https://www.ssl.com/products/content-authenticity/timestamping/
- Q12: https://pypi.org/project/git-ots/ ; https://github.com/ocead/timestamping
- Q13: https://www.usage.ai/blogs/finops/savings-based-cloud-cost-optimization-pricing/
- Q15: https://www.dnv.com/publications/blockchain-for-energy-and-water-efficiency-savings-146715/
- Q16: https://www.entrans.ai/blog/outcome-based-ai-engineering-contract
- Q17: https://gomakethings.com/articles/ship-faster-reduce-costs-and-build-better-systems/ ; https://www.vincentschmalbach.com/flat-rate/
- Q18: https://support.google.com/fiber/answer/12143194 ; https://www.networkworld.com/article/789398/saas-cloud-provider-3tera-announces-five-nines-sla.html
