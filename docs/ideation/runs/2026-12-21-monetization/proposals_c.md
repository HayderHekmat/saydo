# Proposals P11-P15

Decoded from atom sets, one decode per set. Each proposal uses every atom of its set and cites the atom ids. No number is invented: unknown values read "to be measured". Assumptions are marked.

## P11: Retainer with an entrance gate and independently timestamped deliveries

Atoms: A006, A114, A121.

1. **Problem.** A client who hires a solo developer with an agent team cannot check what was delivered and when, and the developer's limited hours are swamped when every request is accepted.
2. **Concept.** The client pays a fixed monthly fee that reserves a set number of the developer's hours, spent running Saydo's agents on the client's tasks. Requests beyond the reserved capacity get an immediate "next month or extra hours" answer instead of joining a slow queue. For every delivery, the hash of its audit log is timestamped by an independent service, so the client can prove what was delivered and when.
3. **Mechanism.** (a) A monthly fee reserves hours; unused hours lapse and extra hours cost an agreed rate (A114). (b) A new request is checked against the hours left before it is accepted, and is refused or deferred at once when it does not fit (A006). (c) At delivery the head hash of the run's ledger is sent to an independent timestamp service, which signs it with the time and never sees the content (A121); the signature goes into the delivery note.
4. **Why it works.** Predictable income for the developer and guaranteed access for the client. The gate keeps the service level for accepted work, and the timestamp replaces trust in the developer's own records.
5. **Needs.** A retainer contract; a count of hours used from the receipts; a client for a public timestamp service; a delivery note with the signature and a verification command.
6. **Risks and assumptions.** This sells the developer's time, so income is bounded by hours and does not scale. Assumption, to be verified: a public timestamp service that follows the common timestamp standard can be used at no or low cost. A timestamp proves when a record existed, not that the work is good.
7. **One test.** Send the head hash of one real ledger to a public timestamp service and verify the answer offline on another computer.

## P12: Shared-savings automation with a timestamped baseline and counted hand-offs

Atoms: A031, A121, A128.

1. **Problem.** A company with a repetitive computer task will not pay up front for automation it does not trust, and after the fact both sides argue about how much was saved.
2. **Concept.** The provider automates the task at its own expense and is paid a share of the measured saving. The baseline measured before the work begins, and every later run record, is timestamped by an independent service so that neither side can rewrite it. The agent asks before each action with side effects and hands over when unsure, and each of those hand-offs is counted as human effort still spent.
3. **Mechanism.** (a) Before automation, the time or cost per task is measured for an agreed period and its record is hashed and timestamped by an independent party (A121). (b) The agent runs the task; before a side effect it states its intent and waits, and it hands the question to a person when it cannot decide (A031). (c) The saving is the baseline minus the remaining human effort, taken from the count of confirmations and hand-offs in the log; the provider receives the agreed share (A128).
4. **Why it works.** The buyer spends nothing up front. The baseline, which is the heart of such a contract, is fixed by a party with nothing to gain, and the remaining human effort is measured by the product itself.
5. **Needs.** A pilot customer with a countable repetitive task; a baseline protocol; a timestamp client; a report of hand-offs from the ledger; a contract with the share and the term.
6. **Risks and assumptions.** Finding and negotiating each customer is sales work that one developer must do. Payment comes late and depends on the customer's cooperation in measuring. Confirmations are a safety step: the price formula must not reward removing them. Assumption: the task's effort can be measured at all.
7. **One test.** One pilot: measure the baseline for two weeks, run the agent for two weeks, and see whether both sides sign the same saving figure.

## P13: Paid attested audit log for organisations

Atoms: A001, A115, A121.

1. **Problem.** An organisation that lets AI agents change files and run commands must later show an auditor or a customer what the agents did, and its own log is not proof because the organisation could have edited it.
2. **Concept.** The free, open core keeps the hash-chained log. A paid organisation add-on sends the log's head hash at intervals to an independent timestamp service and exports an evidence bundle: the chain, the timestamps and a verifier. The bundle proves what the agents did and when without trusting the team that ran them.
3. **Mechanism.** (a) Every agent event is appended to a log in which each entry stores the hash of the one before (A001); this stays free. (b) The add-on is what only an organisation needs: scheduled attestation, retention settings and an export for auditors, sold per organisation (A115). (c) At each interval the current head hash is signed with the time by an independent party that never sees the content (A121); any later edit to an entry before that point breaks the match.
4. **Why it works.** Individuals keep everything they need, and the party with the compliance duty and the budget pays. The independent timestamp turns an internal log into evidence that an outsider can check.
5. **Needs.** A timestamp client and a store for the signatures; an export format and an offline verifier; a licence key or separate binary for the add-on; a price per organisation.
6. **Risks and assumptions.** The add-on can be rebuilt by others from the open core. Assumption: buyers have a rule that asks for such evidence; which rule, and whether a timestamped log satisfies it, is not established. The product must not call the bundle an audit opinion. Signed ledger entries are already on the roadmap and overlap in part.
7. **One test.** Change one old ledger entry after an attestation and check that the verifier names the break; then show the bundle to five people with a compliance role and ask whether they would accept it.

## P14: Price per finished task with a capped cost and an automatic refund

Atoms: A004, A124, A126.

1. **Problem.** Buyers of agent work pay for tokens and time whether or not the work succeeds, and the seller's promise of quality costs the seller nothing.
2. **Concept.** The customer pays a fixed amount per finished task and nothing for a task that does not finish. If a finished task is later shown to have failed by an agreed measurement within a set period, the amount is refunded automatically. The seller's loss on any task is bounded by the task's spending limit.
3. **Mechanism.** (a) The billable unit is a task completed to a standard written before the work, visible in the receipt (A126). (b) A ceiling on tokens and money per task is checked before every model call; a task that hits it stops unbilled (A004). (c) After delivery an agreed measurement is watched for a set period, for example the named check still passes; when it fails, the fee for that task is credited back without a claim (A124).
4. **Why it works.** The buyer pays for results that last. The seller knows its worst case per task before it sets the price, and the refund makes the quality promise believable.
5. **Needs.** Task types with machine-checkable standards and a later re-check; the existing spending limit; a price per task type from measured cost; a credit line on the invoice.
6. **Risks and assumptions.** Assumption: Saydo pays the model with its own API key. The later check can fail for reasons outside the agent's work. Only narrow task types have a standard a machine can check. Customers will send the hardest tasks.
7. **One test.** For one task type, measure the share finished under the ceiling and the share still passing the check after the period.

## P15: No result, no fee, with the audit log as the evidence

Atoms: A001, A126, A127.

1. **Problem.** A team with a backlog of well-defined but unloved work (failing checks, dependency upgrades) will not fund an agent trial, and a vendor paid on results needs proof that its work produced them.
2. **Concept.** The vendor's agents work on the customer's backlog at the vendor's risk. Small items are charged a fixed amount each when completed; larger items whose result has a money value are charged a share of that result, and only if it is achieved. The hash-chained log of each run shows which actions produced the result and settles disputes.
3. **Mechanism.** (a) Items with a clear completion standard are billed a fixed amount when the standard is met, and nothing for failed attempts (A126). (b) Items with a measurable money result are taken on a share of that result, paid only on success, so the vendor accepts only the cases it expects to win (A127). (c) Every run is recorded in a log in which each entry stores the hash of the one before (A001); the log is handed over with the result as evidence of what was done.
4. **Why it works.** A customer with no budget for a trial can still buy, the vendor's selection of cases protects it from hopeless work, and the log replaces argument about who did what.
5. **Needs.** A written completion standard per item; a way to value the larger results; the vendor's own model budget; an intake step in which the vendor may decline an item.
6. **Risks and assumptions.** The vendor funds all model cost before any income. Valuing a result invites dispute. Intake and selection are the developer's own time. Assumption: enough backlog items have a standard a machine can check.
7. **One test.** Take twenty backlog items from one willing team, accept those expected to succeed, and compare the income from the completed ones with the model cost of all accepted ones.
