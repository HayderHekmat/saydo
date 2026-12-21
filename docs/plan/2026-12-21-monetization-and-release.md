# Plan: monetization, release signing and the project page, 2026-12-21

This summarises a review of an outside analysis of Saydo (a Gemini chat titled "Saydo Analysis & Comparison": a comparison with Veda, a pricing proposal and a design for a cloud-credit proxy) against the code and against the monetization run in `docs/ideation/runs/2026-12-21-monetization/report.md`. It records what was decided, what was built on this branch, and what is left to do by hand.

## What the outside analysis got right

- Keep the core free: plan-first approval, receipts, the audit log, voice and bring-your-own-key are why people install Saydo. Never put them behind a payment.
- Sell through a merchant of record (Paddle or Polar) so VAT is handled for you.
- Find out whether anyone pays before building anything.
- The Veda comparison is fair (Veda is a research operating system, Saydo runs on the Windows people already use), but Veda is not a competitor. The real ones are Claude Code, Codex, Cline, OpenCode and Goose.

## Where it does not fit Saydo

1. **The speech relay is not needed.** Saydo's voice mode uses the browser's speech recognition and synthesis (`crates/saydo-ui/assets/app.js`), not Deepgram or Whisper.
2. **The credit relay solves a problem that is already solved.** "Sign in with ChatGPT" and "Sign in with OpenRouter" (0.4.0) remove the API-key step at first start. Reselling model tokens would add provider terms, fraud and abuse of free credits, billing bugs and liability, for a 20 to 25 % margin. The monetization run reached the same result: Google's hosted agent includes the model from 20 USD per seat, so a plan with the model included cannot be priced under it.
3. **A "commercial licence exemption" sells nothing.** Saydo is Apache-2.0, so commercial use is already allowed. Moving to AGPL plus a commercial licence would need a contributor licence agreement and would put off the users Saydo wants.
4. **A Pro licence key cannot be enforced in an open-source program.** Anyone can remove the check. People pay for convenience, support and trust, not for a lock.
5. **A per-seat team plan needs single sign-on, user provisioning and a central policy server.** That is months of work with no demand shown.
6. Some figures in the analysis (competitor prices, a payment provider's shutdown date) were not checked and should be verified before use.

## Decision

| Phase | What | Build cost |
| :- | :- | :- |
| Now | GitHub Sponsors; optionally a one-time "Early Supporter" payment on Polar, with no key check | About an hour |
| Now | Sell one retainer slot (P11 in the monetization run): a monthly fee for hours spent running Saydo on a client's tasks | No code |
| Now | Measure a fixed price per finished task (P01): run 10 to 20 real tasks of one type under the spending limit, and take the share finished and the cost per finished task from the provider's bill | No code |
| When asked | Support contract (P07) for an organisation that already runs Saydo | No code |
| With 50 or more active users | Paid extras such as signed audit-log export and settings sync | Real work |
| Not planned | Cloud credit relay, per-seat team plan, licence change | |

## Built on this branch

- `.github/FUNDING.yml`: the Sponsor button, pointing to GitHub Sponsors. A Polar line is prepared as a comment.
- `README.md`: a "Support and commercial help" section before "Contributing".
- `.github/workflows/release.yml`: a "Sign saydo.exe" step with Azure Artifact Signing, between Build and Package, so the zip and `SHA256SUMS.txt` contain the signed program. It is skipped while the repository variable `SIGNING_ENDPOINT` is unset, so releases keep working unsigned until signing is set up.
- `docs/site/index.html`: a one-page project site (download, features, support, privacy, imprint) in the brand colours, with no cookies, scripts or outside fonts.
- `.github/workflows/pages.yml`: publishes `docs/site` with `docs/img` and `docs/assets` to GitHub Pages when they change on `main`.
- `docs/ideation/runs/2026-12-19-concurrent-desktop/judging/critique_odd.md`: no longer names the edition of the test machine.

## Left to do by hand

Before merging this branch to `main`:

1. Replace every `TODO` in `docs/site/index.html`: the contact address and the imprint (full name and postal address, required by § 5 DDG for a German commercial site). The page is published as soon as it reaches `main`.
2. Apply for a GitHub Sponsors profile; until it is approved the Sponsor link leads nowhere.
3. Turn on Discussions (Settings > General > Features); the README section links to it.
4. Set Settings > Pages > Source to "GitHub Actions".

To turn on release signing:

0. Check eligibility first. Public-trust identity validation in Azure Artifact Signing has been limited by region, with individuals accepted in fewer countries than organisations; confirm that a sole developer in Germany qualifies. If not, use SignPath Foundation (free code signing for open-source projects) or an ordinary code-signing certificate, and replace the signing step accordingly.
1. In Azure, create an Artifact Signing account and a public-trust certificate profile (identity validation of the individual or company comes first), and an app registration with the "Artifact Signing Certificate Profile Signer" role on the account.
2. Add repository secrets `AZURE_TENANT_ID`, `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET`.
3. Add repository variables `SIGNING_ENDPOINT` (for example `https://weu.codesigning.azure.net/`), `SIGNING_ACCOUNT` and `SIGNING_PROFILE`.
4. Push a release tag and check the signature: `Get-AuthenticodeSignature saydo.exe`.

Before selling anything: choose Paddle or Polar, write terms and a refund policy and add them to the site, and register a domain if the GitHub Pages address is not enough.
