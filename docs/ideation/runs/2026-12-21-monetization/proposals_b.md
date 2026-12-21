# Proposals P06-P10

Decoded from atom sets, one decode per set. Each proposal uses every atom of its set and cites the atom ids. No number is invented: unknown values read "to be measured". Assumptions are marked.

## P06: Yearly prepay on machines that sleep, with the obligation booked at sale

Atoms: A005, A090, A095.

1. **Problem.** A solo vendor needs cash early to fund hosting, but cash taken for a year of service is easily spent before the service has been delivered.
2. **Concept.** Customers who pay a year in advance get a fixed discount. Each customer's instance stops when nobody uses it and starts on the next request, so most of the prepaid money is never consumed by hosting. At the moment of sale the vendor books the hosting it now owes for the year and releases the reserve month by month as the real usage arrives.
3. **Mechanism.** (a) A year paid in advance is sold at a fixed percentage below the monthly price (A095). (b) A proxy stops or suspends the idle instance and wakes it on the next request (A090), so hosting cost follows active hours. (c) When the customer pays, the worst-case hosting cost of the term is reserved against the payment; each month the reserve is corrected to the real bill, and only the released part counts as margin (A005).
4. **Why it works.** The discount buys cash and predictable demand, scale to zero keeps delivery cheap, and booking the obligation at commitment shows at any time how much of the cash is really free.
5. **Needs.** A host that stops and wakes machines by request and bills by the second; Saydo running headless behind that proxy; a simple ledger of prepaid terms and reserves; a refund rule for early cancellation.
6. **Risks and assumptions.** Assumption: Saydo builds and runs headless on Linux with a remote token (untested per the README); hosts with this billing shape show Linux guests only, so Windows desktop control is not part of this offer. Scheduled routines need the machine awake and reduce the saving. A waking machine delays the first response. A year's prepayment creates a refund duty if the vendor stops.
7. **One test.** Build Saydo for Linux, run it headless behind an auto-stop proxy and measure the time from a request to a stopped instance until the UI answers.

## P07: Support subscription where the audit log is the ticket

Atoms: A001, A095, A117.

1. **Problem.** Organisations will not depend on free software without someone who must answer, and a solo developer cannot promise an answer time if every ticket needs a call to find out what happened.
2. **Concept.** The software stays free. A yearly, prepaid subscription buys a guaranteed response time from its author. A support request is the excerpt of the hash-chained log for the failed run, whose chain proves it is the unedited record, so the author can diagnose from the record alone.
3. **Mechanism.** (a) Tiers differ by response time and channel (A117). (b) The subscription is sold for a year in advance at a discount on the monthly price (A095). (c) The customer exports the run's entries from the ledger; every entry stores the hash of the one before, so an edited or cut excerpt fails verification (A001). The excerpt contains each model call, tool call, exit code and cost.
4. **Why it works.** The ledger removes the back-and-forth that makes support expensive, which is what lets one person commit to a response time. The buyer pays to bound the cost of an outage.
5. **Needs.** A `support export` command that writes a verifiable excerpt; a written response-time table limited to working hours; a private channel for excerpts; a yearly invoice.
6. **Risks and assumptions.** An excerpt can contain the customer's code and prompts; secrets are replaced by placeholders, but other confidential content is not. One person cannot cover holidays or illness: the commitment must say so. Assumption: enough organisations already run Saydo to need support.
7. **One test.** Take five real failed runs and diagnose each from the ledger excerpt alone; record the time to a correct diagnosis and how often a question back to the user was needed.

## P08: Prepaid task wallet with bounded tasks and a borrowed checkout

Atoms: A082, A092, A107.

1. **Problem.** A solo vendor cannot build billing, invoices and dunning, and customers fear an agent that runs up an open-ended bill.
2. **Concept.** The customer buys a balance in advance through a payment page that the infrastructure provider runs in Saydo's name. Each agent task runs inside an operating-system limit that caps and measures what it consumes. The balance is drawn down by what each task used, and the service stops at zero until the customer tops up.
3. **Mechanism.** (a) The infrastructure provider's checkout carries Saydo's name and logo, keeps the infrastructure charge and remits the rest (A107). (b) The process tree of one task is placed in a kernel job object that caps processor rate, memory and process count and ends every member when the task closes (A082); its accounting gives the consumption of that task. (c) Each task's consumption is charged against the prepaid balance at a published rate, and new tasks are refused at zero (A092).
4. **Why it works.** No credit risk, no invoices, no payment system to build, and a bill that cannot surprise. The job object turns "what did this task cost" into a number the operating system supplies.
5. **Needs.** A provider with a branded checkout whose terms allow resale; a job object around `shell` (already on the roadmap); a balance record per customer; a published rate per unit of consumption.
6. **Risks and assumptions.** Assumption, to be verified: a job object can be created without administrator rights and reports processor time per job. Depends on one provider's checkout. A prepaid balance for one's own service may still fall under payment rules in some countries: to be checked before launch. Model cost is the larger part of a task's cost and is not measured by the job object.
7. **One test.** Run ten tasks, each in a job object, read the accounting and compare the sum with the machine's bill for the same period.

## P09: Free on your own computer, paid for agents that work in background windows

Atoms: A081, A100, A119.

1. **Problem.** A desktop agent on the user's own computer stops when the computer sleeps and takes over the one screen the user is working on.
2. **Concept.** The free edition runs on the user's computer and works only while it is on. The paid edition is the same program on an always-on Windows machine, where each agent observes its own window even when it is covered, so several agents work at once. The plans differ only in how many agents may work at the same time.
3. **Mechanism.** (a) Free: complete, local, limited only by the computer being awake (A119). (b) Paid: the window system renders a single covered window into an image, so each agent watches its own application without bringing it forward (A081). (c) Every plan allows unlimited defined agents; the tier sets how many are awake and working at once, and the rest stay paused (A100).
4. **Why it works.** The reason to pay is the customer's own absence, so the free edition does not have to be crippled. The cap follows the thing that costs money, which is work running at once on the hosted machine.
5. **Needs.** An always-on Windows host; observation of covered windows in the computer tool; a concurrency setting bound to the plan; a way for the customer to watch the hosted desktop.
6. **Risks and assumptions.** To be verified: some applications return blank images when captured while covered. Observation alone is not enough: input still goes through one pointer and one keyboard focus, so agents that click and type still queue. The background-window work is deferred in the team's own plan (ADR 0010, part 5). An always-on Windows machine is the most expensive hosting case.
7. **One test.** Capture three common applications while each is covered by another window and check whether the images are usable.

## P10: Prepaid balance for outside services at cost plus a fixed share, on shared cores

Atoms: A092, A102, A106.

1. **Problem.** An agent that uses paid outside services (search, data, speech) forces the user to open an account with each of them, and a cheap hosted plan leaves the vendor no margin.
2. **Concept.** The hosted instance runs on low-cost shared processor cores. The customer buys a balance in advance, and every paid outside call the agent makes is charged to it at the provider's cost plus a fixed, published percentage. The subscription covers the machine; the percentage is the margin.
3. **Mechanism.** (a) Instances run on virtual cores shared among tenants, the cheapest tier a host sells (A102). (b) Outside services are reached through Saydo's accounts; each call is metered and charged at cost plus the fixed share (A106). (c) The charges draw down a prepaid balance, and paid calls stop at zero while the rest of the agent keeps working (A092).
4. **Why it works.** One balance replaces many accounts for the customer. The margin grows with use without a price list, and the customer can check each charge against the provider's public price.
5. **Needs.** A metering gateway in front of the outside services (the tool-server bridge is the natural place); Saydo's own accounts with those services; a balance record; a host with shared cores.
6. **Risks and assumptions.** Assumption: Saydo runs headless on Linux, because the cheapest shared-core hosts sell no Windows licence. Shared cores give variable speed at busy times. The share of a small spend may not cover the machine: the spend per customer is unknown. The outside services' terms must allow resale of their calls.
7. **One test.** Measure the outside-service spend of five real users for a month and compare the fixed share of it with the monthly cost of one shared-core machine.
