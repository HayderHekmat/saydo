# Frame: monetization, 2026-12-21

Method: skills `idea-atoms` and `alien-ideation` (adapted from arXiv 2603.01092). Run folder: `docs/ideation/runs/2026-12-21-monetization/`. Catalogue: `docs/ideation/catalogue.json` and `catalogue.md`, extended in this run with A088-A137, G24-G33 and eleven actors.

This frame replaces the catalogue's `domain` text for this run. Two of the catalogue's constraints do not apply here: "no hosted service" and "at most two days".

## Domain

Ways for Saydo to earn recurring money. Saydo is an Apache-2.0 agent harness in Rust: one `saydo.exe` with a browser UI, a team of coding agents, plan-first approval, receipts with file hashes, a hash-chained audit log, a spending limit per agent, a secret firewall, voice input and Windows desktop control.

## What an idea must be

One concrete offer that a customer pays for every month or every use: who pays, for what, how the price is set, and what Saydo must build or operate to deliver it.

Hard constraints (a reviewer rejects an idea that breaks any of them):

1. **One developer.** No sales team and no support team. An idea that needs staff to deliver each sale must say who does that work.
2. **The published core stays Apache-2.0.** Paid parts are additions; nothing already released is taken back. (Assumption: the developer holds the copyright of the core.)
3. **The product as it is today.** Single tenant, one shared login token, no accounts, plain HTTP unless a proxy adds TLS (ADR 0008). Desktop control is built for Windows only (`computer_tool.rs`); Linux and macOS are untested (README). An idea that needs accounts, multi-tenancy or Linux must count that as work to do.
4. **The safety guarantees are not for sale.** No idea may weaken the path jail, the command allow-list, the secret firewall, plan-first, the receipts or the user's Stop.
5. **No regulated activity without saying so.** Holding customers' money, insuring a risk or giving an audit opinion is regulated in most countries. An idea that depends on one must name the licensed partner that carries it, or be dropped.
6. **Third-party terms.** Reselling a consumer AI subscription is not assumed to be allowed; the default is the customer's own API key. Reselling a host's machines is allowed only where that host's terms say so.
7. **Small starting money.** Fixed cost before the first paying customer stays under about 100 EUR a month. (Assumption, not stated by the user.)

## Already considered (own-team repertoire, not new ideas)

Listed to the user on 2026-12-21 before this run, and therefore in the `team` repertoire:

- a managed dedicated installation for one team;
- one Windows machine per customer on Orgo, cloned from a prepared machine, metered and stopped when idle;
- Orgo's checkout in Saydo's name;
- a paid team edition on top of the open core (accounts, single sign-on, signed ledger, audit export);
- model credits passed through at the provider's price;
- an image in a cloud marketplace;
- the customer's own model key.

## Evidence: prices as fetched on 2026-12-21

Read by fetch subagents from the vendors' public pages. Parts of the Orgo, one.com and MausBot pages were summarised by the fetch tool, not read word for word. Atoms carry mechanisms only; the numbers are here.

| Vendor | What | Price | Basis |
| :- | :- | :- | :- |
| Rakazo | Standard, hosted, own model | 15 USD a month, with 7.50 USD of computer time that pauses when idle | USD |
| Rakazo | Pro, Max, Ultra | 49, 99, 199 USD a month, with 20, 40, 120 USD of computer time | USD |
| Rakazo | Managed dedicated hosting | 300 USD a month | USD |
| MausBot | Starter, Pro, Max | 15, 49, 99 USD a month, with 100, 300, 800 computer-hours | USD |
| MausBot | Team | 40 USD a month for 2 people, 12 USD per extra person, extra computer-hours 0.05 USD | USD |
| MausBot | Business self-hosted | 299 USD a month for 20 people, 12 USD per extra person | USD |
| Orgo | Starter, Growth, Scale | 29, 99, 399 USD a month for 1, 4, 16 Medium computers | USD |
| Orgo | Medium Linux by the hour | 0.055 USD running, 0.0027 USD stopped | USD |
| Orgo | Medium Windows by the hour | 0.10 USD; Windows add-on 15 USD a month per computer, included on Scale | USD |
| Fly.io | shared-cpu-1x 256 MB to shared-cpu-8x 2 GB | 2.19 to 17.55 USD a month, billed by the second | USD, before tax, Ashburn |
| Fly.io | performance-2x 4 GB | 66.00 USD a month | USD, before tax |
| Fly.io | Stopped machine | 0.15 USD per GB of root disk a month; volumes 0.15 USD per GB a month | USD, before tax |
| netcup | VPS Lite 1 (2 vCore, 4 GB), Lite 2 (4 vCore, 8 GB) | from 5.86 and 9.50 EUR a month, 6 and 3 month minimum | EUR, 19 % VAT included |
| netcup | VPS 1000 (4 vCore, 8 GB) | from 14.50 EUR a month on 12 months | EUR, VAT shown separately as 16.68 |
| one.com | Cloud server S to XXL | not rendered on the page; "from 1 EUR in the first month" | EUR, VAT basis not stated |

Host facts that decide which ideas are possible:

- **Windows.** Orgo sells Windows machines. one.com sells a Windows VPS with a Windows Server 2022 Standard licence included (plans M to XXL; prices not rendered). netcup sells no Windows licence: only a 180-day trial installed by the customer. Fly.io's pages show Linux guests only and do not mention Windows.
- **Billing shape.** Fly.io and Orgo bill by the second and charge a stopped machine for disk only. netcup's Lite plans have minimum terms of 1 to 12 months. netcup's overview page also names hourly billing for some x86 servers (0.010 EUR an hour, from 7.03 EUR a month with VAT); the product was not identified. one.com bills monthly with a 1-month term.
- **Not confirmed.** Whether Orgo's terms allow resale (no terms page loaded). Whether Saydo builds and runs headless on Linux. Whether a Linux desktop runs on a Fly.io shared-CPU machine.

## Decisions fixed before scoring

1. **Pool.** `ideation.py candidates` with k = 3, seed 21, n = 1500 over the whole catalogue (137 atoms). The pool is the first 130 sets that hold at least two monetization atoms (A088 or higher) and were not scored in the two earlier runs. A set with one or no monetization atom is a product feature, not an offer.
2. **Arms.** 10 sets picked by the LLM ("novel, feasible ways to earn recurring money") and 10 random sets with at least one monetization atom, scored blind together with the pool.
3. **Beta.** 0.4, because feasibility matters more here than surprise: the ideas are to be sold by one developer. The mean coherence of the top 8 against the random arm is still reported.
4. **Rank.** Top 12, each atom at most twice.
5. **Decode.** The 12 ranked sets, plus the 2 best-scoring LLM picks and 1 random set for the arm comparison.
6. **Actors.** `groupbots` holds Rakazo and MausBot together, as in the earlier runs, so its repertoire is the union of both price lists. Availability is therefore not understated for either.
7. **Web searches in the critique** use generic terms only, with no project details.
