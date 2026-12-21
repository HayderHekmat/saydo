# Appends the 2026-12-21 monetization atoms to docs/ideation/catalogue.json and catalogue.md. Run once:
# python -I extend_catalogue.py <docs/ideation dir>
import json, re, sys
from pathlib import Path

root = Path(sys.argv[1])
cat_path = root / "catalogue.json"
cat = json.loads(cat_path.read_text(encoding="utf-8"))
assert len(cat["atoms"]) == 87, "already extended"
old_atoms = json.dumps(cat["atoms"])

cat["domain"] += (" Extended 2026-12-21 for monetization (ways for Saydo, the renamed Valence, to earn recurring money):"
	" atoms A088-A137 are pricing, hosting, distribution and assurance mechanisms. For that run the constraints"
	" 'no hosted service' and 'at most two days' do not apply; see runs/2026-12-21-monetization/frame.md.")

# id, ref, type, actor
SOURCES = [
	("S36", "rakazo.com/pricing and github.com/elie222/rakazo README, fetched 2026-12-21", "product", "groupbots"),
	("S37", "mausbot.com/pricing and mausbot.com, fetched 2026-12-21 (page tail summarised by the fetch tool)", "product", "groupbots"),
	("S38", "orgo.ai/pricing.md and docs.orgo.ai (introduction, templates, invoicing, billing, account limits), fetched 2026-12-21", "product", "orgo"),
	("S39", "fly.io/pricing?view=full and docs.fly.io (autostop/autostart, suspend and resume), fetched 2026-12-21", "product", "flyio"),
	("S40", "netcup.com/en/server/vps-lite, /server/vps and /vserver-reseller, fetched 2026-12-21", "product", "netcup"),
	("S41", "one.com/de-de/vps and /de-de/vps/windows, fetched 2026-12-21 (prices not rendered)", "product", "onecom"),
	("S42", "open-core and open-source software vendors", "general practice", "opencore"),
	("S43", "managed-service providers and agencies", "general practice", "msp"),
	("S44", "cloud marketplaces and app stores", "general practice", "cloudmkt"),
	("S45", "utility, telecom and airline pricing", "general practice", "utilities"),
	("S46", "insurance", "general practice", "insurance"),
	("S47", "audit, notary and escrow services", "general practice", "accounting"),
	("S48", "outcome-based contracts (contingency fees, energy performance contracting, engine power-by-the-hour, service-level credits, per-resolution pricing of AI agents)", "general practice", "outcome"),
	("S49", "franchising, trade certification and consumer-goods business models", "general practice", "retail"),
	("S50", "the monetization options listed to the user on 2026-12-21 before this run, README.md and docs/adr/0008-local-only-ui.md", "spec", "team"),
]
cat["sources"] += [{"id": i, "ref": r, "type": t, "actor": a} for i, r, t, a in SOURCES]

# (name, text, group, sources, origin). An actor's repertoire is derived from the sources: it uses an atom when one of
# the atom's sources is its own.
NEW = [
	("Idle-paused compute allowance", "A subscription includes a fixed monthly allowance of computer time for the customer's agent, and the meter runs only while the agent is actually using its computer and pauses when it is idle. The seller's cost follows real use, so a low flat price can cover a machine that is always available but seldom busy.", "G24", ["S36", "S37", "S50"], "domain"),
	("Stopped machine billed for storage only", "A virtual machine that is stopped or suspended is billed only for the disk it keeps, at a small fraction of its running price, and running time is billed by the second. Keeping a customer's environment in existence costs almost nothing, so the cost of a hosted customer is set by hours of use rather than by the number of customers.", "G24", ["S38", "S39"], "domain"),
	("Scale to zero with wake on request", "A proxy in front of a machine stops or suspends it after a period without incoming requests and starts it again when the next request arrives; a stopped machine cold-starts in seconds, and a suspended one, restored from a memory snapshot, resumes in well under a second. The user sees an always-on service while the operator pays only for active time.", "G24", ["S39"], "domain"),
	("Exhausted allowance queues work without overage", "When a customer's monthly allowance is used up, further background work waits in a queue until the allowance resets or the plan is upgraded, and the customer's own interactive requests are served first; nothing is charged beyond the plan price. The bill is capped by construction, and the wait itself is the prompt to upgrade.", "G24", ["S36", "S37"], "domain"),
	("Prepaid balance", "The customer buys a balance in advance, each use draws it down at a published rate, and service stops when the balance reaches zero until it is topped up. The seller carries no credit risk and sends no invoices, and the buyer cannot be surprised by a bill.", "G24", ["S45"], "adjacent"),
	("Capacity charge plus usage charge", "A bill has two parts: a fixed charge for the peak capacity the customer may draw at any moment and a variable charge for the amount actually consumed. The fixed part pays for equipment that must stand ready and the variable part for what running it costs, so a customer who needs a large reserve but uses little still pays for the reserve.", "G24", ["S45"], "adjacent"),
	("Longer minimum term on smaller plans", "The cheapest plans require the longest minimum contract and the largest plans the shortest, so the customers who bring the least margin are committed for the longest time. The fixed cost of acquiring and setting up a small customer is recovered over a guaranteed period.", "G25", ["S40"], "domain"),
	("Prepaid term discount", "A customer who pays for a year or more of capacity in advance, or commits to a minimum monthly spend, gets a fixed percentage off the pay-as-you-go price. The seller gets cash early and predictable demand to buy capacity against; the buyer trades flexibility for price.", "G25", ["S36", "S38", "S39", "S40"], "domain"),
	("Introductory price without minimum term", "The first billing period is sold at a token price and later periods at the regular price, with no minimum term and a short notice period. Trying the service costs almost nothing, and the seller relies on the effort of moving away to keep the customer afterwards.", "G25", ["S41"], "domain"),
	("Yield management", "Capacity that perishes if unused (a seat on a departing flight, an idle machine-hour) is sold at different prices to different buyers according to how early they commit and which restrictions they accept, with the price moving as the remaining capacity shrinks. Each unit is sold close to the most its buyer would pay instead of at one average price.", "G25", ["S45"], "adjacent"),
	("Regional price multipliers", "The same machine size is priced with a published multiplier per region that reflects what capacity costs the provider there, while storage carries no multiplier. Customers who need a particular location pay its real cost, and the others are steered toward the cheapest region.", "G25", ["S39"], "domain"),
	("Pooled resource plan", "A plan buys a pool of processor cores and memory that the customer may divide among any number of machines of any size; machines beyond the pool run at an hourly rate from prepaid credit. The price is tied to the total capacity in use at once rather than to the number of machines, so the customer can reshape its fleet without changing plan.", "G26", ["S38"], "domain"),
	("Concurrency-capped plan", "Every plan allows an unlimited number of defined agents, and the tiers differ only in how many may be awake and how many may work at the same moment; agents above the cap stay paused. The limit follows the resource that costs money (machines running at once), and the customer feels it as waiting rather than as a wall.", "G26", ["S37"], "domain"),
	("Seat price with a shared allowance that grows per seat", "A team plan has a base price that covers the first two people and a fixed price for each further person, and every added person also adds a fixed amount to a compute allowance that the whole team shares. Revenue grows with team size while light and heavy users balance each other inside one pool.", "G26", ["S37"], "domain"),
	("Shared rather than dedicated cores", "Virtual processor cores are sold as shared, not dedicated: more virtual cores are sold than physical cores exist, because tenants rarely peak at the same moment, and plans with guaranteed cores cost more. The low price of the shared tier comes from this statistical multiplexing, and its cost is variable performance at busy times.", "G26", ["S40"], "domain"),
	("Risk pooling", "Many parties each pay a small, certain premium into a common fund, and the few who suffer a large loss are paid from it. Because individual losses are largely independent, the fund's total payout is far more predictable than any member's own loss, so an unbearable individual risk becomes a small fixed cost.", "G26", ["S46"], "adjacent"),
	("Model usage at the provider's price", "The seller meters each customer's use of third-party AI models and charges exactly the provider's price with no markup, earning its margin on the subscription and on compute instead. Customers have no reason to route usage elsewhere, and the seller's price cannot be undercut by going to the source.", "G27", ["S36", "S37", "S50"], "domain"),
	("Bring your own model account", "The plan contains no AI model usage: the customer connects its own provider key or existing subscription login, and the provider bills the customer directly. The seller's costs stop depending on how hard each customer drives the models, which is the least predictable cost in an agent product.", "G27", ["S36", "S37", "S50"], "domain"),
	("Cost-plus on metered third-party services", "Calls to paid external services made on the customer's behalf are charged at the provider's cost plus a fixed published percentage. The margin scales with use without a price list to maintain, and the customer can verify the charge against the provider's public price.", "G27", ["S36"], "domain"),
	("Branded pass-through checkout", "An infrastructure provider runs the payment page in the reseller's name, logo and colours, keeps its own infrastructure charge from each payment and remits the remainder to the reseller; the end customer never opens an account with the provider. A reseller can sell a hosted service without building billing, tax handling or a payment relationship.", "G27", ["S38", "S50"], "domain"),
	("Franchising", "An independent operator runs a business under another company's brand, playbook and supply chain and pays a share of its revenue as royalty. The brand owner grows without employing staff or funding each outlet, and local operators carry local sales and service.", "G27", ["S49"], "adjacent"),
	("Certification mark for trained partners", "Only parties that have passed a training and an audit may use a protected mark such as 'certified installer', and they pay a recurring fee to keep it. Buyers get a quality signal, partners get demand, and the owner of the mark earns from an ecosystem it does not staff.", "G27", ["S49"], "adjacent"),
	("Managed dedicated instance", "The vendor sets up, updates and keeps running a single-tenant private installation for one organisation, reachable only over that organisation's private network, for a flat monthly fee. The buyer gets the isolation of self-hosting without operating it, and the vendor sells its operating knowledge instead of shared infrastructure.", "G28", ["S36", "S43", "S50"], "domain"),
	("One machine per customer cloned from a prepared machine", "A fully configured machine is prepared once and copied, disk state included, for each new customer, so every customer runs a private instance of single-user software. Isolation between customers comes from the machine boundary, and software that was never built for several tenants can be sold as a hosted service.", "G28", ["S38", "S43", "S50"], "domain"),
	("Onboarding call bundled into the middle tiers", "Plans above the entry tier include a short scheduled call in which a person helps the customer set up its first working configuration. The call removes the main cause of early cancellation (never reaching a first success) and gives the seller a direct view of what customers try to do.", "G28", ["S37", "S43"], "domain"),
	("Pay per hour of operation", "The customer pays a fixed rate for each hour the equipment actually operates, while the maker keeps ownership and carries all maintenance and repair. The maker earns only when the equipment works, so reliability becomes the maker's own profit lever instead of the customer's problem.", "G28", ["S48"], "adjacent"),
	("Retainer", "A client pays a fixed monthly fee that reserves a set number of hours of an expert's time; unused hours lapse and extra hours are billed at an agreed rate. The expert gets predictable income and the client gets guaranteed access without negotiating each task.", "G28", ["S43"], "adjacent"),
	("Open-core split by buyer", "The features an individual practitioner needs are free and open source, and the features only a manager or an organisation needs (central administration, single sign-on, audit export, policy enforcement) are sold. The free edition spreads through individuals, and payment is asked from the party that has a budget and a compliance duty.", "G29", ["S42", "S50"], "domain"),
	("Commercial licence alongside the open one", "The copyright holder offers the same code under an open-source licence and, for a fee, under a commercial licence with different terms such as a warranty, an indemnity or the right to embed it in a closed product. Organisations whose legal or procurement rules cannot accept the open terms pay for the alternative.", "G29", ["S42"], "domain"),
	("Paid support with a response-time commitment", "The software is free and a subscription buys a guaranteed response time from the people who wrote it, with higher tiers answering faster and through more direct channels. Organisations pay to bound the cost of an outage, not for the code.", "G29", ["S37", "S39", "S42"], "domain"),
	("Sponsor-first releases", "New features are released first to recurring sponsors and opened to everyone once a stated funding level is reached or a set time has passed. Sponsors pay for early access rather than exclusive access, so the project stays open while still giving a reason to pay.", "G29", ["S42"], "domain"),
	("Free while your own computer is on", "The free edition runs on the user's own computer and therefore works only while that computer is awake and online; the paid edition is the same software on a machine that never sleeps. The reason to pay is the customer's own absence, so the free edition is complete rather than crippled.", "G29", ["S37"], "domain"),
	("Self-hosted organisation licence priced per seat", "An organisation runs the software on its own server and pays a flat base for a block of users plus a fee per additional user, receiving an administration console, its own branding and domain, and support. Usage is uncapped because the hardware is the customer's, so the price follows the number of people served and the seller has no infrastructure cost.", "G29", ["S37"], "domain"),
	("Third-party timestamp attestation", "An independent party receives the cryptographic hash of a record, signs it together with the current time and returns the signature, without seeing the record's content. Anyone can later prove the record existed unchanged at that time by relying on the independent party rather than on the record's owner.", "G30", ["S47"], "adjacent"),
	("Independent audit opinion", "An independent examiner inspects an organisation's records and controls against a published standard and issues a signed opinion that outsiders (customers, lenders, regulators) rely on; the organisation being examined pays. The value sold is the examiner's independence and reputation, not the inspection work.", "G30", ["S47"], "adjacent"),
	("Escrow", "A neutral third party holds the buyer's payment and releases it to the seller only when agreed conditions are verifiably met, returning it otherwise. Two parties that do not trust each other can trade, and the holder earns a fee for carrying that trust.", "G30", ["S47"], "adjacent"),
	("Service credit on measured failure", "The seller promises a measurable level of service and automatically refunds a set part of the fee for every period in which the measurement falls short. The promise is believable because breaking it costs the seller money, and the buyer needs no dispute to be compensated.", "G30", ["S48"], "adjacent"),
	("Behaviour-priced premium", "A recorder installed with the insured party logs how it actually behaves (for a driver: speed, braking, hours on the road), and the premium is set from that record instead of from group averages. Careful parties pay less, the insurer prices a risk it can observe, and the record settles disputes about what happened.", "G30", ["S46"], "adjacent"),
	("Price per resolved outcome", "The customer is charged a fixed amount each time an automated agent completes a defined unit of work to an agreed standard (for example a support request closed without a person stepping in) and nothing for attempts that fail. The price is tied to the value the buyer receives, and the cost of the agent's failed or wasteful attempts stays with the seller.", "G31", ["S48"], "domain"),
	("Contingency fee", "The provider is paid a share of the result only if the result is achieved, and nothing otherwise. The provider carries the risk of the work, so it accepts only cases it expects to win, and a client without funds can still buy the service.", "G31", ["S48"], "adjacent"),
	("Shared-savings contract", "The provider installs and runs an improvement at its own expense and is paid a share of the measured saving against a baseline agreed before the work began. The buyer spends nothing up front, and the method for measuring the baseline becomes the core of the contract.", "G31", ["S48"], "adjacent"),
	("Cloud marketplace listing with a software fee", "A ready-to-run machine image is listed in a cloud provider's marketplace; the buyer launches it inside its own cloud account, and the provider adds an hourly software fee to the buyer's infrastructure bill and passes it on to the software vendor after a commission. The purchase uses a budget and a supplier the buyer has already approved, and the vendor runs no infrastructure.", "G32", ["S36", "S44", "S50"], "domain"),
	("Platform revenue share on third-party extensions", "A platform hosts extensions made by third parties, handles discovery, payment and delivery, and keeps a percentage of each sale. The platform earns from work it did not do, and each extension makes the platform more valuable to the next buyer.", "G32", ["S44"], "domain"),
	("One-click deployment onto third-party hosts", "The project publishes a button or template that provisions the software on a named hosting provider in the user's own account, with secrets generated automatically. Installation stops being a skill barrier, and the hosting provider, not the project, carries the infrastructure and the billing.", "G32", ["S36", "S44"], "domain"),
	("Referral credit", "An existing customer who brings in a new paying customer receives account credit, and the new customer receives a discount or a trial. Acquisition is paid only on success, and in the seller's own product rather than in cash.", "G32", ["S38", "S44"], "domain"),
	("Licence-bearing and scarce resources as add-ons", "Resources that carry a third-party licence or are scarce (a commercial operating-system licence, residential network addresses, custom domains) are priced as separate per-unit add-ons on the lower plans and folded into the top plan. Customers who need them pay their real cost, and their inclusion becomes a reason to move up.", "G32", ["S38", "S41"], "domain"),
	("Razor and blades", "The durable base product is sold at or below cost, and the profit comes from a consumable that only fits that base and must be bought again and again. The low entry price wins the installation, and the recurring consumable carries the margin.", "G32", ["S49"], "adjacent"),
	("Data location as a plan choice", "The customer chooses the country or region in which its machine and data are kept, and the provider states which certifications that location holds. Buyers bound by data-protection or sector rules can purchase at all, and the location becomes a property they pay for.", "G33", ["S36", "S40", "S41"], "domain"),
	("Preconfigured appliance with a subscription", "The software is sold already installed on a small dedicated device that the customer plugs into its own network, with a subscription for updates and support. The buyer gets physical control of its data and a purchase it understands as equipment, and the seller avoids hosting while still earning recurring revenue.", "G33", ["S49"], "adjacent"),
	("Rented physical devices from stock", "Physical devices that cannot be virtualised under their maker's terms (for example phones or desktop computers of one brand) are kept in a rack and rented by the month, one whole device per customer, while stock lasts. Scarcity and the licence barrier let the provider price them far above virtual machines.", "G33", ["S38"], "domain"),
]
assert len(NEW) == 50 and len({n[0] for n in NEW}) == 50
for i, (name, text, g, src, origin) in enumerate(NEW, 88):
	cat["atoms"].append({"id": f"A{i:03d}", "name": name, "text": text, "group": g, "sources": src, "quality": "strong", "origin": origin})

SUPER = {
	"G24": "What the customer pays follows the time a resource is actually active rather than the time it exists: a meter that pauses when idle, a parked state that costs almost nothing, a balance or allowance that bounds the total, so an always-available service can be sold cheaply to customers who use it seldom.",
	"G25": "One and the same capacity is sold at different prices according to what the buyer commits to (a term, an advance payment, a restriction, a location), so the seller recovers fixed costs from the customers who would otherwise leave soonest and fills capacity that would otherwise go unsold.",
	"G26": "Many independent demands are served from one common pool sized for their combined peak rather than for the sum of their individual peaks, because they rarely peak together; the price is tied to the pool, and the saving from sharing is split between seller and buyers.",
	"G27": "A seller stands between a customer and a third party's product or brand and earns from the position rather than from making the thing: it passes the third party's cost through openly, adds a visible percentage, lends or borrows a name, and lets the other party carry the cost it cannot predict.",
	"G28": "The customer pays for a private thing kept working by the people who know it best: one instance per customer, set up and run by the vendor or its expert, priced by the month or by the working hour, so the vendor sells its operating knowledge and carries the reliability risk.",
	"G29": "The same software exists in a free form and a paid form, and the line between them is drawn where the paying party's own need begins (an organisation's control and compliance, a legal term, a guaranteed answer, early access, running while the user is away), so the free form stays complete enough to spread.",
	"G30": "Trust is sold as a product: a party with nothing to gain from the outcome records, signs, holds or measures something for two others, or a seller binds itself to pay on a measured failure, so a claim can be relied on without trusting the party that makes it.",
	"G31": "The price is tied to a measured result instead of to effort or access: the provider is paid per outcome, on success only, or from the saving it produces, so the risk of wasted work moves to the provider and the definition of the measurement becomes the contract.",
	"G32": "Revenue comes through somebody else's channel or from what attaches to the base product: a marketplace or host that already has the buyer's account, customers who bring customers, extensions and add-ons that sell on top of a cheap or free base.",
	"G33": "Where the computation physically sits is itself the product: a chosen country, a device in the customer's own building or a rented physical machine, sold to buyers for whom location, possession or a hardware licence decides whether they can buy at all.",
}
for g, s in SUPER.items():
	cat["groups"].append({"id": g, "super_atom": s, "members": [a["id"] for a in cat["atoms"] if a["group"] == g]})

src_actor = {s["id"]: s["actor"] for s in cat["sources"]}
LABELS = {
	"orgo": "Orgo (cloud computers for AI agents)", "flyio": "Fly.io (machines billed by the second)",
	"netcup": "netcup (VPS with contract terms)", "onecom": "one.com (VPS, Linux and Windows)",
	"opencore": "Open-core and open-source software vendors", "msp": "Managed-service providers and agencies",
	"cloudmkt": "Cloud marketplaces and app stores", "utilities": "Utility, telecom and airline pricing",
	"insurance": "Insurance", "outcome": "Outcome-based contracts", "retail": "Franchising, trade certification and consumer goods",
}
by_id = {a["id"]: a for a in cat["actors"]}
for a in cat["atoms"][87:]:
	for actor in sorted({src_actor[s] for s in a["sources"]}):
		if actor not in by_id:
			by_id[actor] = {"id": actor, "label": LABELS[actor], "repertoire": []}
			cat["actors"].append(by_id[actor])
		by_id[actor]["repertoire"].append(a["id"])

# Checks: old atoms untouched, every new atom grouped and used by at least one actor, no actor empty.
assert json.dumps(cat["atoms"][:87]) == old_atoms
assert all(act["repertoire"] for act in cat["actors"])
for a in cat["atoms"][87:]:
	assert sum(a["id"] in g["members"] for g in cat["groups"]) == 1, a["id"]
	assert any(a["id"] in act["repertoire"] for act in cat["actors"]), a["id"]

def dump(obj):
	out = ["{", f'\t"domain": {json.dumps(obj["domain"], ensure_ascii=False)},']
	keys = ["sources", "atoms", "groups", "actors"]
	for k in keys:
		out.append(f'\t"{k}": [')
		out.append(",\n".join("\t\t" + json.dumps(x, ensure_ascii=False) for x in obj[k]))
		out.append("\t]," if k != keys[-1] else "\t]")
	out.append("}")
	return "\n".join(out) + "\n"

cat_path.write_text(dump(cat), encoding="utf-8", newline="\n")

# catalogue.md: domain line, counts line, table rows and the new groups.
users_of = lambda aid: ", ".join(act["id"] for act in cat["actors"] if aid in act["repertoire"]) or "-"
md_path = root / "catalogue.md"
md = md_path.read_text(encoding="utf-8")
adj = sum(a["origin"] == "adjacent" for a in cat["atoms"])
n = len(cat["atoms"])
md = md.replace(md.split("\n")[2], cat["domain"], 1)
md, hits = re.subn(r"87 atoms, \d+ adjacent-field \(\d+%\), 23 groups, 27 actors\.",
	f"{n} atoms, {adj} adjacent-field ({round(100 * adj / n)}%), {len(cat['groups'])} groups, {len(cat['actors'])} actors."
	" A088-A137, G24-G33 and the last 11 actors were added on 2026-12-21 for monetization.", md)
assert hits == 1, "counts line not found"
head, groups = md.split("## Groups (super-atoms)")
rows = "".join(f"| {a['id']} | {a['group']} | {a['origin']} | {a['name']} | {users_of(a['id'])} |\n" for a in cat["atoms"][87:])
grows = "".join(f"- **{g['id']}** ({', '.join(g['members'])}): {g['super_atom']}\n" for g in cat["groups"][23:])
md = head.rstrip("\n") + "\n" + rows + "\n## Groups (super-atoms)" + groups.rstrip("\n") + "\n" + grows
md_path.write_text(md, encoding="utf-8", newline="\n")
print(n, adj, len(cat["groups"]), len(cat["actors"]))
