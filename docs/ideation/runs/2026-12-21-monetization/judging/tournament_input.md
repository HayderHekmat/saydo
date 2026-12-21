# Tournament input

Six offers by which a solo developer of an open-source agent harness could earn recurring money. Each is given in the form it has after review. Labels are arbitrary.

Constraints that apply to all: one developer with no sales or support team; the open-source core stays free; the product today is single tenant, has no user accounts and controls the desktop on Windows only; safety features may not be weakened; fixed cost before the first paying customer stays under about 100 EUR a month.

**K1.** Support subscription. The software stays free. An organisation pays a year in advance for a guaranteed response time from the author, limited to working hours. A support request is an export of the tamper-evident run log, which the author can verify and diagnose from without a call. Nothing is built until one named organisation that already runs the software asks for a contract.

**K2.** Price per merged task with a refund. The customer pays a fixed amount for each task whose result the customer merges within a set period, and nothing otherwise. The vendor pays the AI model; a hard spending limit per task bounds the vendor's loss on a failed task. If the merged change is reverted or its agreed check fails within the period, the fee is credited back automatically.

**K3.** Managed installation with an outside watchdog and automatic credit. The vendor runs a private instance per customer, copied from one prepared machine. A watchdog outside the instance expects a regular sign of life; a gap is counted only when an independent outside probe of the instance also fails. The watchdog then restarts the instance, and the customer's bill is reduced by a set amount per gap, capped at the monthly fee.

**K4.** Retainer with an entrance gate. A client pays a fixed monthly fee that reserves a set number of the developer's hours, spent running the agents on the client's tasks. Only a limited number of requests are active at once; a request that does not fit gets an immediate "next month or extra hours" answer. Each delivery note carries an independent timestamp of the run log's hash as a free extra. First step: sell one retainer slot before building anything.

**K5.** Fixed price per finished task on a machine that sleeps. The customer pays a fixed amount per finished task and nothing for an unfinished one. "Finished" means a check command supplied by the customer, fixed in the plan the customer approved and run by the harness, has passed. The vendor pays the AI model; a hard spending limit per task bounds its loss. The task runs on a hosted machine that is stopped, and billed for disk only, between tasks.

**K6.** Token-price first month, then pay per applied result. The first month costs a token amount with no minimum term. After that the customer pays a fixed amount for each result it applies or merges. A second, read-only agent reviews every result before it is offered, as a filter only; it does not decide the bill. The service is hosted by the vendor.
