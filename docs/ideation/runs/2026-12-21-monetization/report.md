# Report: monetization, 2026-12-21

Frame and the decisions fixed before scoring: `frame.md`. Full proposals: `proposals_a.md`, `proposals_b.md`, `proposals_c.md`. Reviews with search logs: `judging/critique_a.md`, `critique_b.md`, `critique_c.md`. Tournament: `judging/tournament.json`.

All scores are structured judgments by LLM judges, not measurements. The "closest existing offer" entries come from the reviewers' web searches and were not checked again. Where nothing was found, that does not establish novelty.

## Result in short

- **No alien idea was found.** All 15 proposals got a general novelty risk of "high": each has a close existing offer. The run's value is in which combinations survived review and in what the reviews fixed.
- **Kept, in tournament order:** P11 retainer with an entrance gate (10 wins), then P01 fixed price per finished task and P02 watchdog with automatic credit (7 wins each, 1 to 1 against each other), P07 support subscription (4), P03 pay per applied result (1), P14 price per merged task with refund (1).
- **Three things to do, cheapest first:**
	1. Sell one retainer slot before building anything (P11).
	2. Measure whether a fixed price per finished task can work: the completion rate and model cost of one task type under the spending limit (P01, with P14's refund and P03's "customer applies it" rule folded in).
	3. Add the outside watchdog and capped credit as a clause of the managed installation, not as an offer of its own (P02).
- **Hosting.** The deciding variable is Linux or Windows, not the host's billing shape. A plan at the 15 USD level of Rakazo and MausBot is reachable with a headless Linux instance: on a small always-on netcup VPS, or on a small Fly.io or Orgo machine that is stopped when idle. When this run was scored, Saydo on Linux was untested; it was built and run headless there afterwards (see "Linux test" below). A real host, a live model call and the memory the agents need are still open. A Windows desktop instance costs about 10 USD per 100 hours on Orgo plus a 29 USD monthly plan for the account, and has to be priced well above 15 USD.
- **Model.** Checked after the run (see "Google check" below): Google's own hosted agent includes the model from 20 USD per seat, so a flat Saydo plan with the model included cannot be priced under it. The customer brings the model, and model credits at the provider's price are an option.
- **Catalogue.** It grew from 87 to 137 atoms (A088-A137), from 23 to 33 groups (G24-G33) and from 27 to 38 actors. 46 of 137 atoms (34 %) come from adjacent fields. The intruder check passed for all 8 groups with four or more members.

## Host check

Prices as fetched on 2026-12-21; the full table with currency and VAT basis is in `frame.md`.

| Host | Windows | Billing shape | Fit for Saydo |
| :- | :- | :- | :- |
| Orgo | Yes, self-serve | By the second; a stopped machine pays for disk only; public HTTPS address per machine; checkout in the reseller's name | The only host examined that covers the product as it is today. Resale terms not confirmed. By default the public address opens only for workspace members signed in to Orgo; opening it to anyone is a paid feature, and whether an end customer then needs an Orgo account is not stated. |
| Fly.io | Not mentioned; Linux guests shown | By the second; stopped or suspended machines pay for disk only; a proxy stops and wakes machines | Cheap for a small headless Linux instance that is mostly idle; at 4 GB it costs more per hour than Orgo. The Linux test passed locally (see below); Fly.io itself was not tried. |
| netcup | No licence sold; 180-day trial only | Monthly, with minimum terms of 1 to 12 months on VPS Lite; its overview page also names hourly billing for some x86 servers (0.010 EUR an hour, from 7.03 EUR a month with VAT), product not identified | Out for paid Windows hosting. The cheapest always-on Linux examined, and always-on keeps Routines running. On a Lite plan the vendor carries the term when a customer leaves. |
| one.com | Yes, Windows Server 2022 licence included (plans M to XXL) | Monthly, 1-month term | Possible for always-on Windows. Prices did not render on the page, and no provisioning API was found. |
| MausBot, Rakazo | Not hosts | They set the market price for a hosted agent | 15 USD a month buys 100 computer-hours (MausBot) or 7.50 USD of computer time (Rakazo), on Linux. |

What one customer's machine costs, from those prices. The rows differ in size, so compare within a size:

| Instance | Size | 100 active hours | Note |
| :- | :- | :- | :- |
| Orgo Medium Windows, by the hour | 2 vCPU, 8 GB | 10.00 USD | Plus about 2 USD for the stopped hours. Not sold by the hour on the free tier: the account needs the 29 USD Starter plan. |
| Orgo Medium Linux, by the hour | 2 vCPU, 8 GB | 5.50 USD | Plus about 2 USD for the stopped hours |
| Fly.io performance-2x | 4 GB | 9.17 USD | Plus 0.15 USD per GB of disk a month |
| Fly.io shared-cpu-8x | 2 GB | 2.44 USD | Plus disk |
| Fly.io shared-cpu-4x | 1 GB | 1.22 USD | Plus disk |
| netcup VPS Lite 2, always on | 4 vCore, 8 GB | 9.50 EUR for the whole month | 3-month minimum term, VAT included |
| netcup VPS Lite 1, always on | 2 vCore, 4 GB | 5.86 EUR for the whole month | 6-month minimum term, VAT included |

- The memory a customer's agents need on Linux is to be measured. The idle server takes about 13 MB on Windows (README) and about 12 MB on Linux (measured in the Linux test); the commands the agents run decide the rest. Fly.io is the cheapest only if 1 to 2 GB is enough.
- A 15 USD plan leaves almost nothing on Windows and most of the price on a small Linux machine. Saydo's coding-agent core runs on Linux as far as the test below went; desktop control is not part of a Linux instance.
- Not priced: the sandbox providers that Rakazo and MausBot themselves use for their bots' computers (their pages name E2B, Daytona, Boat and others). They are a third class of supplier next to VPS hosts and Orgo.

## Beta and the guard

Beta was fixed at 0.4 before scoring because feasibility matters more here than surprise.

| | Mean C | Mean A |
| :- | :- | :- |
| Pool (130 mechanical sets) | 3.09 | 3.13 |
| Random arm (10) | 2.65 | 2.80 |
| LLM arm (10) | 5.50 | 4.15 |
| Top 8 at beta 0.4 | 5.62 | 3.31 |
| Top 8 at beta 0.7 | 4.12 | 2.31 |

At beta 0.4 the top 8 are 2.97 above the random arm in coherence. The two coherence passes differed by 2 or more points on 1 of 150 sets.

## Kept ideas

C is the mean of two coherence scores (1-7), A the mean of the two highest actor availability scores (1-7), F the fused score at beta 0.4 (z-scores over the pool). Novelty risk is given as general / specific.

### P11: retainer with an entrance gate (10 tournament wins)

A client pays a fixed monthly fee that reserves a set number of the developer's hours, spent running Saydo's agents on the client's tasks. Requests that do not fit get an immediate "next month or extra hours" answer, and each delivery note carries an independent timestamp of the run log's hash.

- **Atoms:** A006 admission control, A114 retainer, A121 third-party timestamp attestation. Arm: pool.
- **Scores:** C 4.0, A 2.5, F 0.67.
- **Verdict:** fix. Novelty risk high / medium. Closest: flat-fee "one active request at a time" subscriptions sold by solo developers.
- **Fix:** the timestamp is a free extra, not the product. Sell the slot first.
- **One test:** offer one retainer slot to one prospective client and see whether it is bought before anything is built.
- **Limit:** income is bounded by the developer's hours.

### P01: fixed price per finished task on a machine that sleeps (7 wins)

The customer pays a fixed amount for each task the agent finishes and nothing for one it does not finish. Saydo pays the model, the spending limit bounds the loss on a failed task, and the hosted machine is stopped between tasks.

- **Atoms:** A004 budget circuit breaker, A089 stopped machine billed for storage only, A126 price per resolved outcome. Arm: pool.
- **Scores:** C 6.0, A 3.0, F 1.39.
- **Verdict:** fix. Novelty risk high / medium. Closest: a code-change product that bills only for merged changesets.
- **Fix:** "finished" is a check command that the customer supplies, fixed in the approved plan and run by the harness, never chosen by the agent.
- **One test:** run a fixed list of real tasks of one type under the limit; measure the share finished and the real model cost per finished task. It needs no host and no customer.
- **Note:** the reviewer points out that the live Gemini path is not yet verified end to end (roadmap), so the cost must be taken from the provider's bill, not from the counter.

### P02: outside watchdog with an automatic credit (7 wins)

Each customer's private instance sends a regular sign of life to a watchdog that runs elsewhere. When the sign and an independent outside probe both fail, the watchdog restarts the instance and the next bill is reduced by a set amount, capped at the monthly fee.

- **Atoms:** A035 watchdog timer, A111 one machine per customer cloned from a prepared machine, A124 service credit on measured failure. Arm: pool.
- **Scores:** C 6.0, A 3.0, F 1.39.
- **Verdict:** fix. Novelty risk high / medium. Closest: hosted-agent service levels with outside monitoring and tiered credits.
- **Fix:** it is a clause of the managed installation that the team already listed, not an offer of its own.
- **One test:** hang the agent loop on a test instance on purpose; the watchdog must detect it, restore the instance and write the credit record with no person involved.

### P07: support subscription where the audit log is the ticket (4 wins)

The software stays free, and an organisation pays a year in advance for a guaranteed response time in working hours. A support request is a verifiable excerpt of the hash-chained log, so the author can diagnose without a call.

- **Atoms:** A001 hash-chained event ledger, A095 prepaid term discount, A117 paid support with a response-time commitment. Arm: pool.
- **Scores:** C 5.0, A 3.5, F 0.74.
- **Verdict:** fix. Novelty risk high / medium. Closest: support contracts with guaranteed response times sold by single maintainers, and vendor support bundles.
- **Fix:** build and sell nothing until one named organisation that already runs Saydo asks for a contract.
- **One test:** diagnose five real failed runs from the ledger excerpt alone and record the time and the questions that had to go back to the user.

### P03: token-price first month, then pay per applied result (1 win)

The first month costs a token amount with no minimum term; after that the customer pays a fixed amount per result. A second, read-only agent reviews each result before it is offered.

- **Atoms:** A045 peer review of a finished answer, A096 introductory price without minimum term, A126 price per resolved outcome. Arm: pool.
- **Scores:** C 5.0, A 2.0, F 1.32.
- **Verdict:** fix. Novelty risk high / medium. Closest: "verified resolution" pricing of support agents.
- **Fix:** the billing event is the customer applying or merging the result; the reviewer only filters. As decoded, the seller's own reviewer decided the bill, and an empty review counts as approval (ADR 0005).
- **One test:** on a sample of real answers, compare the reviewer's approval with the customer's own acceptance.
- **Note:** after the fix it is close to P01 and P14. Treat the three as one offer.

### P14: price per merged task with a refund (1 win)

The customer pays a fixed amount per task whose result it merges within a set period, and the fee is credited back if the merged change is reverted or its check fails in that period. The spending limit bounds the seller's loss per task.

- **Atoms:** A004 budget circuit breaker, A124 service credit on measured failure, A126 price per resolved outcome. Arm: LLM pick.
- **Scores:** C 5.5, A 3.5, F 0.97.
- **Verdict:** fix. Novelty risk high / medium. Closest: an agentic batch-change product billed only when a changeset is merged.
- **Fix:** the finish event is the customer's merge, not the agent's own check. That moves it close to the existing offer.
- **One test:** for one task type, measure the share finished under the limit and the share still passing the check after the period.

## Dropped ideas

| Id | Idea | Atoms | C / A / F | Arm | Reason |
| :- | :- | :- | :- | :- | :- |
| P04 | Marketplace image with a token-price first month | A096, A111, A129 | 7.0 / 4.5 / 1.27 | pool | Restates the marketplace image the team already listed; marketplaces already offer trials. Its launch test is worth keeping. |
| P05 | Pay per working hour, own model, credit for bad hours | A105, A113, A124 | 6.0 / 3.5 / 1.20 | pool | Pay by the hour rewards a slow agent; existing products already sell this unit; the meter is not built. |
| P06 | Yearly prepay on sleeping machines, obligation booked at sale | A005, A090, A095 | 5.0 / 3.5 / 0.74 | pool | A payment term on a hosted plan, not an offer; Linux headless is unconfirmed; stopping when idle drops Routines. |
| P08 | Prepaid task wallet with bounded tasks and a borrowed checkout | A082, A092, A107 | 5.0 / 3.5 / 0.74 | pool | A job object measures only shell processor time, not model cost; needs accounts; resale through the checkout is unconfirmed. |
| P09 | Free locally, paid for agents in background windows | A081, A100, A119 | 5.0 / 3.5 / 0.74 | pool | Input stays serial (ADR 0010), so the concurrency cap cannot be delivered; the rest is the always-on Windows hosting already listed. |
| P10 | Prepaid balance for outside services at cost plus a share | A092, A102, A106 | 5.0 / 3.5 / 0.74 | pool | The reviewer found search-service terms that forbid resale and a market fee of 3 to 5 percent; needs a multi-tenant gateway. |
| P12 | Shared savings with a timestamped baseline | A031, A121, A128 | 4.0 / 2.5 / 0.67 | pool | Turns confirmations, a safety control, into the price meter; per-customer sales overload one developer. |
| P13 | Paid attested audit log for organisations | A001, A115, A121 | 7.0 / 4.5 / 1.27 | LLM pick | Without the timestamp it is the team edition already listed; the timestamp is small, copyable and already in a public draft standard. |
| P15 | No result, no fee, with the log as evidence | A001, A126, A127 | 5.5 / 3.5 / 0.97 | random | P14 without the cost cap plus P12's valuation disputes; a log written by the vendor settles nothing. |

## Comparison of arms

- **Pool (mechanical selection):** 12 decoded, 5 kept with a fix, 7 dropped. The winner of the tournament, P11, came from here and shared the lowest coherence of the twelve with P12.
- **LLM picks:** more coherent (5.50 against 3.09) and more available (4.15 against 3.13) than the pool. Of the two decoded, P13 shared the highest coherence of the run with P04 and was dropped as already considered; P14 was kept and came last.
- **Random:** mean coherence 2.65. The one decoded set, P15, was dropped.
- Availability scores were mostly 1: the repertoires are small, so U separated the sets only weakly. Coherence did most of the ranking.

## Deviations

1. The catalogue's own frame ("no hosted service", "at most two days") was replaced for this run by `frame.md`.
2. The pool was filtered to sets with at least two monetization atoms, and to the first 130 of the 420 raw sets that passed; the other 1,370 raw sets were not scored.
3. The proposals were written by the orchestrating model, not by separate decoders. The reviewers and judges were fresh subagents.
4. Tournament: two judges, one per order; each judge saw every pair once. 17 of 30 games went to the first-named offer.
5. `groupbots` holds Rakazo and MausBot as one actor. Orgo, Fly.io, netcup and one.com hold only the mechanisms their price pages show.
6. Parts of the Orgo, one.com and MausBot pages were summarised by the fetch tool. The one.com prices never rendered.
7. The reviewers were told to search with generic terms only. Their logged queries were searched for the project's and the owner's names afterwards, with no hit; queries they did not log cannot be checked.
8. The frame lists "stopped when idle" as already considered, but atom A089 (stopped machine billed for storage only) was not put into the `team` repertoire. P01's availability is therefore slightly understated. It was not rescored.
9. Two assumptions in the frame are the run's own, not the user's: fixed cost under about 100 EUR a month before the first customer, and that the developer holds the copyright of the core.

## Linux test, added on 2026-12-21 after the run

The run's first open question was tested the same day. Scope: Ubuntu 24.04 on WSL2, x86_64, as root, no display, Windows programs removed from the path. The scripts and outputs are in a `wsl-saydo-test` folder on the test machine, not in the repository.

| Stage | Result |
| :- | :- |
| Build (`cargo build --locked --release -p saydo-cli`, Rust 1.98.0) | Passes after 7 apt packages: `build-essential pkg-config libwayland-dev libpipewire-0.3-dev libegl-dev libgbm-dev libclang-dev`. Clean build 77 to 99 s, binary 21.8 MB. |
| Tests (`cargo test --workspace --locked`) | 159 passed, 0 failed, 1 ignored. Five Windows-only tests do not run: one Sentinel test for network and device paths and four desktop-control tests. |
| Start with no display | Answers after about 400 ms; nothing in the server log. Idle memory about 12 MB. |
| Remote token gate | No token 401, wrong token 401, unlisted host name 403, foreign `Origin` 403, right token 200. |
| Demo turn and ledger | Plan, approval and review complete; `ledger verify` passes. |
| Live turn through the UI server | With a stub script as the custom CLI backend (no model key): the agent ran `cargo --version` (exit 0) and wrote a file with a receipt; `curl` and `../../etc/passwd` were refused by the Sentinel. The same through `saydo run`. |

What it changes:

- A headless Linux instance of the coding-agent core is possible, so the cheap hosting shape in the host check is available in principle. Desktop control stays a Windows offer.
- The program links against `libgbm`, `libwayland-client`, `libxcb` and `libdrm`. A server image needs them even with computer use off, and the binary was built against the C library of Ubuntu 24.04.
- With `--host 0.0.0.0`, a request addressed to the machine's IP is refused (403): a hosted instance must list its public name in `SAYDO_UI_HOSTS`, as ADR 0008 says.
- P06 was dropped partly because Linux was unconfirmed. That reason no longer holds; its other reasons do.

Not tested: a real host, a live model call from the Linux binary, MCP servers, the code graph, Routines, and `computer_use` switched on.

## Google check, added on 2026-12-21 after the run

Question asked after the run: can Saydo be offered the way Grok Bot is, hosted with the model included, and does Google offer anything that helps? This section was not part of the scoring. Pages were fetched on 2026-12-21; "not on the pages read" means exactly that, not that Google lacks the feature.

Context, from earlier fetches. Grok Bot is hosted only and includes the model inside the X subscription (30, 100 and 200 USD a month); this comes from Rakazo's comparison page and a web search, xAI's own pages were not opened. Rakazo and MausBot do not include the model: the customer brings a key or a subscription, and Rakazo also sells optional model credits from 20 USD a month at the provider's price.

Google sells its own counterpart, the Gemini agent (`cloud.google.com/gemini/agent`, `cloud.google.com/gemini/pricing`):

| Point | What the pages say |
| :- | :- |
| Price | Team Standard 20 USD per seat per month billed annually (25 USD monthly), Team Premium 100 USD (125 USD monthly) with five times the usage, Enterprise from 30 USD per seat. Team is for up to 200 seats. |
| Model | Included, with "generous usage limits"; no number is given. Gemini and Claude models, OpenAI in preview. |
| Workspace | "The Gemini agent is included in your Workspace plan." |
| Features | Every task runs in an isolated cloud sandbox; it asks for approval before acting; one persistent memory; MCP connectors and Google-reviewed partner plugins. |
| Not on the pages read | A plan for individuals, scheduled or recurring tasks, a minimum number of seats, countries, a marketplace for third-party agents, a revenue share. |

What Google offers a vendor:

| Item | Finding |
| :- | :- |
| Gemini API, paid, per 1M tokens (input / output) | Hydrogen 1.50 / 7.50 USD, Neon 3.00 / 15.00 USD, Carbon 4.00 / 20.00 USD. Cached input is read at 0.05 times the input price. |
| Cache writes | From 12 January 2027 a cache write on a Gemini 4 model costs 1.25 times the input price. |
| Free tier | Hydrogen only; Neon and Carbon have none. Free-tier content is used to improve Google's products, so it cannot serve customers. Whether it is available in the EU was not on the part of the page read. |
| Google for Startups, Start tier | Up to 2,000 USD of credits for one year. Conditions: founded within 24 months, planning to seek venture funding, a live website that describes company and product, a business email on the same domain. The tiers of 200,000 USD and more need venture funding. Whether a single unregistered founder can apply is not stated. |
| Cloud Run | Bills only while a request runs, with a monthly free allowance. Not tried with Saydo. |

What it changes:

- A flat plan with the model included cannot be priced under Google's. A Saydo plan at about 30 USD with a model allowance would cost more than the Gemini agent at 20 USD, which Workspace customers get in their plan. xAI and Google sell their own model at their own cost; Saydo would buy it at list price.
- The model is better sold the way Rakazo sells it: the customer brings a key or a subscription, and model credits at the provider's price are an option. Ten USD of credits buys about 4.4 million input and 0.44 million output tokens on Hydrogen, or half of that on Neon, if input outweighs output ten to one (an assumption, not a measurement).
- Saydo differs from the Gemini agent where Google's pages are silent: the source is open and the program can run on the customer's own machine, every action leaves a receipt in a hash-chained ledger, the customer chooses the model, and on Windows it controls the desktop.
- Saydo's prompt caching is tuned for Gemini 4. The cost of a turn has to be measured again after 12 January 2027.
- Google's use to Saydo is as a model supplier and, if the Start tier's conditions are met, as a source of credits. No sales channel was found.

Not verified: whether a customer's Google AI Pro subscription may be used through the `agy` CLI on a hosted server (the terms were not read); whether Cloud Run fits a program that keeps its ledger and settings on local disk and runs Routines inside the UI server; the listing terms for partner plugins and the MCP catalogue.

## Open questions

- May a customer's Google AI Pro subscription be used through `agy` on a hosted server? Read Google's terms before offering it.
- Can a single founder without a registered company get the Start tier credits?
- What does one Saydo turn cost on Hydrogen and Neon, before and after the cache-write change of 12 January 2027?
- Does Saydo run on a real Linux host with a live model call, and how long does a stopped instance take to answer? The local test above does not cover these.
- Does `computer_use`, switched on with no display, fail cleanly or stop the server on Linux?
- Do Orgo's terms allow resale, and can an end customer open a machine's public address without an Orgo account? No terms page loaded; ask Orgo in writing.
- How much memory do a customer's agents need? It decides between Fly.io, netcup and Orgo for a Linux instance.
- What are one.com's Windows VPS prices, and can machines be provisioned by API?
