# Proposals P01-P05

Decoded from atom sets, one decode per set. Each proposal uses every atom of its set and cites the atom ids. No number is invented: unknown values read "to be measured". Assumptions are marked.

## P01: Fixed price per finished task on a machine that sleeps

Atoms: A004, A089, A126.

1. **Problem.** A small team wants agent work done but will not buy a subscription whose value it cannot predict, and does not want to pay for attempts that fail.
2. **Concept.** The customer pays a fixed amount for each task the agent finishes to an agreed standard and nothing for a task it does not finish. Saydo runs the task on a hosted machine and pays the model itself. The spending limit bounds what one task can cost Saydo, and the machine costs almost nothing between tasks.
3. **Mechanism.** (a) "Finished" is defined per task type before the work starts, as something the receipt can show: the approved plan ran, every command exited 0, the named check passed (A126). (b) Each task gets a hard ceiling on tokens and money, checked before every model call; a task that reaches it stops and is not billed (A004). The ceiling is therefore the largest loss a failed task can cause. (c) The customer's machine is stopped when no task runs and is billed to Saydo for disk only (A089), so a customer who sends no tasks costs close to nothing.
4. **Why it works.** The price is tied to what the buyer receives. The seller's risk per task is capped by a mechanism the product already has, and idle customers do not eat the margin.
5. **Needs.** A hosted machine per customer on a host that bills stopped machines for disk only; a task-type catalogue with machine-checkable "finished" rules; Saydo's own model key and a price per task type set from measured cost; a billing step fed by receipts.
6. **Risks and assumptions.** Assumption: Saydo pays the model through its own API key (allowed by the frame; not a consumer subscription). Customers will send the hardest tasks (adverse selection). "Finished" can be disputed where the check is weak. The completion rate under the ceiling is unknown.
7. **One test.** Run a fixed list of real tasks of one type under the ceiling and measure the share finished and the model cost per finished task; the price must exceed that cost with room for the failures.

## P02: Hosted instance with an outside watchdog and an automatic credit

Atoms: A035, A111, A124.

1. **Problem.** A customer who lets scheduled agent routines run on a hosted machine cannot see whether the agent loop is alive, and a solo vendor's promise of reliability is not believable.
2. **Concept.** Each customer gets a private machine copied from one prepared machine. A small watchdog outside that machine expects a regular sign of life from Saydo's loop. When the sign is missing, the watchdog restarts the instance into a safe state and records the gap, and the customer's next bill is reduced by a set amount for every recorded gap.
3. **Mechanism.** (a) A prepared machine with Saydo installed is copied for each customer (A111). (b) Saydo's heartbeat sends a signal to a watchdog that runs elsewhere; if the signal does not arrive in time, the watchdog forces a defined state: agents stopped, machine restarted, routines resumed (A035). The supervised loop cannot switch the watchdog off by hanging. (c) Every missed interval is a measured failure, and the plan refunds a fixed part of the fee per interval without a claim from the customer (A124).
4. **Why it works.** The credit makes the promise cost the seller money, so it is believable, and the watchdog both produces the measurement and repairs the fault without a person.
5. **Needs.** A host that can copy machines and restart them through an API; a watchdog process on separate infrastructure; a heartbeat endpoint in Saydo; a credit line on the invoice.
6. **Risks and assumptions.** One developer cannot be on call: the watchdog must repair alone, and the credit must be capped at the monthly fee. A restart interrupts a running task. The watchdog is itself a single point of failure. Assumption: the host's terms allow resale.
7. **One test.** Hang the agent loop on a test instance on purpose and check that the watchdog detects it within the interval, restores the instance and writes the credit record, with no person involved.

## P03: Token-price first month, then pay per reviewed result

Atoms: A045, A096, A126.

1. **Problem.** Buyers do not know what an agent's work is worth before they have seen it, and a per-result price needs an acceptance rule that does not depend on the seller's word.
2. **Concept.** The first month costs a token amount with no minimum term. After that the customer pays a fixed amount per result, and a result counts only when a second, read-only agent has reviewed and approved it and the customer has not rejected it within a set period.
3. **Mechanism.** (a) The first billing period is sold at a token price, with a short notice period (A096). (b) Every answer is read once by a second agent that returns approval or a request to revise, with reasons (A045); the verdict is stored in the receipt. (c) Billing counts approved results only; revised-then-approved counts once, and rejected or unapproved work costs nothing (A126).
4. **Why it works.** The review step gives the billable unit a written, inspectable definition, and it also raises the quality of what is billed. The token first month lets the customer see the acceptance rate before paying per result.
5. **Needs.** The existing second-opinion feature run on every billable answer; a counter over receipts; a rejection button with a deadline; a price per result type.
6. **Risks and assumptions.** The reviewer is the seller's own agent and decides the bill: a conflict of interest, softened only by the customer's right to reject. Customers may reject good work to avoid paying. Review doubles part of the model cost. Assumption: who pays the model is set per plan (customer's own key or included).
7. **One test.** On a sample of real answers, compare the reviewer's approval with the customer's own acceptance; billing by review is only fair if the two agree at a rate to be measured.

## P04: Marketplace image with a token-price first month

Atoms: A096, A111, A129.

1. **Problem.** Companies that would use Saydo cannot buy from an unknown solo vendor, and the vendor cannot afford to run machines for them.
2. **Concept.** A prepared machine with Saydo installed is published as an image in a cloud provider's marketplace. The buyer starts it in its own cloud account, the provider adds a software fee to the buyer's bill and pays Saydo, and the first period is sold at a token price with no minimum term.
3. **Mechanism.** (a) One machine is prepared once (Saydo, remote token, TLS proxy) and becomes the image every customer copies (A111). (b) The image is listed in the marketplace with an hourly software fee that the provider collects and remits after its commission (A129). (c) The listing's first period is priced at a token amount, without a term (A096).
4. **Why it works.** The buyer uses a supplier and a budget it has already approved, the vendor runs nothing, and each customer's instance is isolated by its own cloud account.
5. **Needs.** A marketplace seller account (a registered business and tax details); an image build that passes the provider's checks; a first-start step that creates the login token; a Windows image if desktop control is to be included.
6. **Risks and assumptions.** Close to what the team already listed (a marketplace image). Assumption: the provider allows free-trial or low first-period pricing on a listing. Seller onboarding takes weeks. A Windows image carries the provider's licence fee on the buyer's side.
7. **One test.** Share the image privately with one outside person and measure the time from launch to a working, token-protected UI with no help.

## P05: Pay per working hour of the agent, own model, credit for bad hours

Atoms: A105, A113, A124.

1. **Problem.** A flat subscription overcharges the customer who uses the agent rarely, and a seller that includes model usage cannot predict its own cost.
2. **Concept.** The customer connects its own model account, so the seller has no token cost. The customer pays a fixed rate for each hour the hosted agent actually works, while Saydo owns and maintains the instance. Hours in which the measurements show the agent was failing are credited back automatically.
3. **Mechanism.** (a) The plan contains no model usage; the provider bills the customer directly (A105). (b) The meter counts hours in which an agent turn was running, taken from the receipts, and the rate covers hosting, updates and repair (A113). (c) An hour counts as failed when the ledger shows a defined failure, for example the instance was down or the loop guard stopped a stuck agent; failed hours are refunded without a claim (A124).
4. **Why it works.** The seller earns only when the agent works, so reliability is the seller's own profit lever, and the cost the seller cannot predict sits with the party that controls it.
5. **Needs.** A hosted instance per customer; a meter over the ledger; written definitions of "working" and "failed"; a monthly invoice with credits.
6. **Risks and assumptions.** Pricing by the hour rewards a slow agent: the seller earns more when the work takes longer, which is against the customer's interest. The failure definitions can be gamed in either direction. Assumption: the ledger records enough to classify every hour.
7. **One test.** Classify one week of real runs into working and failed hours from the ledger alone and compare with a person's classification of the same week.
