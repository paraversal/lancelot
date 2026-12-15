# Plan — Payment methods and ticket fees

Status: built, all five phases · 2026-12-15 · now in [requirements v0.14](../requirements.md), which counts where the two differ, and the [technical design](../technical-design.md)

## Why

Today each tier has one fee percentage (`TierDraft.fee_bp`, R-TKT-10). Real fees don't work like that:

- They depend on **how a ticket was paid**, not on what was bought. PayPal charges 0,39 € + 2,99 % of the payment, a bank transfer charges nothing, and both can pay for the same Regular ticket.
- PayPal's fixed part is charged **once per payment**, so once per order, not once per ticket. Its percentage is taken from the **full** amount, not from what's left after the fixed fee.
- The money of each method **arrives in a different place**: PayPal's in the PayPal balance, a transfer's in the bank. Today an event has one ticket account (`TicketSettings.account`), so PayPal sales are booked to the bank before the money is there.
- A ticket shop may one day charge its own fee per ticket, on top of the payment fee. That fee doesn't depend on the payment method.
- In planning, fees are typed by hand as a budget estimate. On a larger event they are a big enough cost to be worth working out properly.

## Decisions

1. **Payment fees move from tiers to payment methods.** A tier keeps name, price, quota and aliases. A method has a name, aliases, a fixed fee, a percentage fee, what the fee is charged per, an account and a planned share.
2. **Every ticket has a payment method; it is never empty.** An event always has at least one method, and one of them is its **default**. A new event starts with one method called `Default`, with no fees. Tickets without a payment value (no payment column, or an empty cell) get the default method. See [Why the method is required](#why-the-method-is-required).
3. **The payment column is configured like the tier column.** Its name is set in the sheet plugin's settings, it is off until a name is entered, and its values are mapped to methods through aliases, the way tier names are mapped to tiers (R-TKT-2, R-TKT-4). The association's sheet has no such column today.
4. **The fixed fee is charged once per order** for new methods (`charged per: order`). Methods can also be `charged per: ticket`, for migrated fees (below) and for payment providers that charge that way.
5. **The percentage is taken from the gross**, never after the fixed fee: per order, `fee = fixed + round_half_up(order gross × bp)`.
6. **A shop fee per ticket**, set on the event: a fixed amount and a percentage of the ticket price, both 0 by default. It applies to every sold ticket, whatever its method, and is booked to the same `Ticket fees` category. Nobody needs it today, so it's a small addition that stays hidden at 0.
7. **Migrated events keep their exact figures.** Old tier fees become per-ticket methods, so no closed event changes by a cent.
8. **Fees are still never refunded** (R-TKT-15). That matches PayPal today. A fully cancelled order still paid its fee.
9. **Planning works out fees** from an expected payment mix and an average order size, instead of a typed estimate. Without order IDs it uses one ticket per order, the same as the booked figures.
10. **No presets.** Fees are whatever the treasurer types in.

### Why the method is required

A nullable method would make "no method" mean "no fee" implicitly. The required one is better because:

- **The default case can have fees.** The association's sheet has no payment column, but everything may still go through PayPal. With a required method, the treasurer sets PayPal's fees on the default method and it's correct without any column. With a nullable method, "no method" is stuck at no fee.
- **What you see is what's booked.** The import review, the Tickets page and the entries show `Default` with its fees (often 0 €). Nothing happens that isn't on screen.
- **One code path.** Fees, entries, refunds, planning and the mix all work on methods only. "No method" would need its own branch in each, and its own share in the planning mix.

The cost is one extra row in Settings, created for the treasurer. It can be renamed (`Bank transfer`, `PayPal`) but not deleted while it is the default. The last method can't be deleted at all.

## The model

### Payment method

| Field         | Type                    | Notes                                                                                                      |
| ------------- | ----------------------- | ---------------------------------------------------------------------------------------------------------- |
| `name`        | text                    | Shown in the import review, the tier form, manual sales                                                    |
| `aliases`     | text[]                  | What the payment column writes for it, matched like tier aliases (R-TKT-2). The name itself always matches |
| `fixed`       | `Cents` ≥ 0             | 0,39 € for PayPal                                                                                          |
| `fee_bp`      | 0 … 9999                | 299 for 2,99 %, entered with up to two decimals like today                                                 |
| `charged_per` | `order` \| `ticket`     | Default `order`                                                                                            |
| `account`     | asset account, optional | Where its money arrives from the sheet. Needed only to import tickets of this method, like today's setting |
| `planned_bp`  | 0 … 10000               | Planned share of tickets, for planning only (R-BUD-5). Shares are normalised over methods                  |
| `position`    | integer                 | List order                                                                                                 |

On the event:

- `default_method`: required, one of its methods.
- `shop_fixed` (`Cents`) and `shop_fee_bp`: the shop fee per ticket, both 0 by default.
- `planned_order_size` in hundredths of a ticket (`150` = 1,5 tickets per order), default `100`. Planning data only. It is not an assumption, because assumptions are whole numbers.

`TicketSettings.account` goes away: each method has its own account.

### Tickets, orders and methods

- `BatchTicket` gets `method: Option<String>`: the raw payment value. `None` or an empty value means the default method. The core resolves it, so both plugins behave the same.
- An import row's key stays **(order, tier)**. The method is a property of the row, stored resolved, never empty. (Changed in phase 1 from a key of (order, tier, method): a method is how an order was paid, not what was sold, so it shouldn't make conflicts.)
- **With order IDs,** all rows of an order must have the same method. A sheet that mixes them is listed as a problem in the review (R-TKT-4) and blocks the import, never split silently.
- **Without order IDs,** all tickets of a tier in one import must have the same method, or the import is blocked the same way. Changes are still found per tier (R-TKT-12).
- A **changed method** on an order between imports is no conflict: the order follows the latest sheet, and its fee and the account its money arrives in follow with it.
- An order that left the sheet keeps the method it had in the last import it appeared in.
- A **manual sale** has a method too, chosen in its form. The form preselects the first method without fees, or the default when every method has fees. A manual sale is one order. Its money still goes to the destination chosen on the sale (R-TKT-7); the method only sets its fee.
- **Unmapped payment values block the import** until they are mapped, like tier names (R-TKT-4). The review offers each unknown value:
  - map it to an existing method, which adds an alias
  - or create a method with that name

  The review also shows how many tickets fell back to the default because their cell was empty.

- **Changing the default** doesn't change what was already imported: rows keep the method they resolved to. It applies to the next import.

### The fee rule (replaces R-TKT-10)

All in integer cents, half-up to the cent, in `lancelot-core` only (R-COR-6). A ticket's fees are the payment fee plus the shop fee:

- **Payment fee, per order:** for each order, `fixed + round_half_up(gross of its sold tickets × fee_bp)`. An order with no sold tickets (all corrected) pays nothing.
- **Payment fee, per ticket:** for each ticket, `fixed + round_half_up(price × fee_bp)`, times the count. This is today's rule plus a fixed part.
- **Without order IDs** the event has no real orders, so a per-order method is charged per ticket, as if every ticket were its own payment. That is cautious, and booked fees can then come out above the provider's statement. The method form and the import review say so.
- **Shop fee:** for each ticket, `shop_fixed + round_half_up(price × shop_fee_bp)`, times the count. It doesn't depend on orders or methods.
- **Sold tickets** of an order are the same as today (R-TKT-15): what the latest import has, plus its cancelled tickets that left the sheet. Fees stay on cancelled tickets.

One function computes this, e.g. `ticket_fees(event, method, orders) -> Cents`. Every entry, figure and preview uses it.

### Generated entries (replaces technical design §3.4 for imports)

- **One `income` transaction per method** of the latest import, instead of one per tier: `Tickets −gross`, `Ticket fees +fees` when there are any, the method's account `+net`. A fixed fee belongs to an order and an order can span tiers, so a per-tier entry would have to split it. The description lists the tiers, e.g. `12 × Regular, 3 × Early Bird · PayPal`.
- `Origin::TicketImport { tier }` becomes `Origin::TicketImport { method }`. It keeps its id while the method exists, as entries do today.
- **Manual sales:** `Tickets −gross`, plus `Ticket fees +fees` and the destination `+net` when there are fees. Otherwise unchanged.
- **Refunds** default to the account the money arrived in: **the order's method account** for sheet orders, the sale's destination for manual sales (R-TKT-15). Still overridable.
- **Reconciliation:** `book_figure` currently treats one ticket account specially ([ledger.rs](../../crates/lancelot-core/src/ledger.rs)). It has to do the same for every method account, with each method's own sheet income by date.

## Migration `0002_payment_methods.sql`

Released migrations are never edited, so this is a new file. The store already takes a backup before migrating, and opening a file regenerates the ticket entries and warns if money moved. So the SQL moves settings and links; money is checked afterwards.

1. **New tables:** `payment_method` and `payment_method_alias`. Add to `event`:
   - `default_method_id`
   - `shop_fixed = 0`, `shop_fee_bp = 0`
   - `planned_order_size = 100`
2. **One method per distinct tier `fee_bp`**, with `fixed = 0`, `charged_per = 'ticket'`, `account = event.ticket_account_id`, `planned_bp` split evenly. Naming:
   - only one distinct fee: `Default`
   - several: `Fee 2,5 %`, `No fee`, in tier order
   - an event with no tiers: one `Default` method with no fee

   The default method is the one of the first tier, or the only one.

3. **Manual sales need a method without fees,** because they had none. Use the migrated `No fee` method if there is one; otherwise add `No fee` (0, 0, `order`, no account), but only if the event has manual sales.
4. **Rebuild `ticket_import_row`** with `method_id NOT NULL`, keeping the key `(import_id, order_id, tier_id)`, filled from each tier's method. SQLite can't add a required reference column in place, so this is a table rebuild.
5. **Rebuild `ticket_manual_sale`** with `method_id NOT NULL`, filled from step 3.
6. **Rebuild generated import transactions** to the new identity: for each method, keep the lowest-id `ticket_import` transaction of its tiers, set its `origin_id` to the method, replace its lines with the per-account sums of the old ones, and move attachments and change-log references from the others to it before deleting them. This keeps money and attachments, so opening the file has nothing to recalculate.
7. **Drop** `ticket_tier.fee_bp` and `event.ticket_account_id`.
8. **Also in Rust:**
   - `SCHEMA_VERSION = 2`, the new entry in `MIGRATIONS`.
   - `store::read_book` has to migrate a copy of an older file now (the compile-time assert in [store/mod.rs](../../crates/lancelot-core/src/store/mod.rs) is the reminder). Templates and "copy from another event" use it.
   - `Book::regenerated` compares per (origin, account) sums instead of line lists, so a different line order is not reported as moved money.

**Exactness.** Migrated methods are per-ticket with no fixed fee, manual sales get a method without fees, and the shop fee is 0. That's exactly today's rule, so every figure stays the same. Step 6 makes the stored entries match too.

**Tests.**

- A schema-1 sample file (in `fixtures/`, kept by `tests/sample_file.rs`) with tiers at two different fees, imports with order IDs, a manual sale, a cancellation with refund, a reconciliation on the ticket account and an attachment on a generated entry.
- After migrating: the same balances, budget figures, reconciliation and attachments, and no `ticket_income_regenerated` warning.
- The same for a sample without order IDs, and one whose tiers all have the same fee and no manual sales, which ends up with a single `Default` method.
- `read_book` on a schema-1 file leaves the file untouched.

## Planning

Fees affect planning in three places. All three use one core function.

**Expected fee per ticket** at a price `p`: the shop fee, plus for each method `m` with share `s_m` (normalised to 1):

- per order: `s_m × (fixed_m ÷ order size + p × bp_m)`
- per ticket: `s_m × (fixed_m + p × bp_m)`

summed and rounded half-up once. Example: 15 € ticket, PayPal only, 2 tickets per order, no shop fee: 0,195 € + 0,449 € → **0,64 €**, 4,3 %. At 5 € it is 0,34 €, 6,9 %.

**Mix and order size:**

- Before any ticket is sold, the planned values from the methods and the event.
- Once tickets have been sold, what was actually sold: the share of sold tickets per method, and the average tickets per order.
- **Without order IDs, the order size is always 1.** In that case the booked fees charge every ticket as its own payment, and planning has to predict what will be booked, not what the provider charges. The order size input is then disabled, with a note on why. Whether the event has order IDs is known before the first import from the sheet plugin's setting, and fixed after it (R-TKT-3).

This follows how break-even already works (R-TKT-9: "the average net price sold so far, or of the tiers while nothing has sold").

### 1. Budget (R-BUD-1, R-BUD-4)

- A budget line on the **Ticket fees** category can have the estimate **Fees on ticket income** instead of an amount or quantity × unit price. Its estimate is the expected fee on the event's ticket income estimate:
  - a ticket income line with quantity × unit price: quantity × expected fee at that unit price
  - a ticket income line with an amount: amount ÷ the tiers' average price for the count, at the average price
- It scales with assumptions automatically, because the income lines do.
- New events and the default template get one such line when they have ticket income lines.
- The forecast does not change: the ticket categories already follow what is booked (`follows_the_tickets` in [budget.rs](../../crates/lancelot-core/src/budget.rs)).
- Schema: a third estimate kind on `budget_line`. Not in 0002: it comes with phase 4, in migration 0003 if it needs a column.

### 2. Break-even (R-TKT-9)

`Profitability` uses price − expected fee as each tier's net price, instead of `tier.money(1).net`. With PayPal's fixed fee, cheap tiers now show they bring in less than they seem to.

### 3. What-if plugin

- `netPrice(price, feeBp)` in [scenario.ts](../../app/src/lib/plugins/what-if/scenario.ts) is replaced by the core's expected fee, passed in with the tier figures, so the plugin has no fee rule of its own.
- New knobs:
  - **Share per method**, when there is more than one. With two methods that's one slider. With more, one per method, normalised.
  - **Tickets per order**, when the event has order IDs.
- The scenario bridge gets a **fees** step, so "what does pushing bank transfer save?" is one figure.

### Showing it

- The tier form shows, next to the price, the expected fee and net per ticket, and the fee per method.
- The methods list shows each method's effective rate at the average ticket price.

## Work, in order

Each phase ends with `just check` passing and the app usable.

1. **Core model and migration.**
   - `PaymentMethod`, the default method, the shop fee, and the fee rule with property tests (per order vs per ticket, rounding, grouping, the shop fee).
   - Migration 0002 with the sample-file tests, `read_book` migrating a copy, `regenerated` comparing by account.
   - Tiers lose `fee_bp`.
   - Entries per method, refunds, reconciliation.
   - Commands for methods and the shop fee in `lancelot-service` and the bridge, with generated TS types.

   Done. Beyond the list: the expected fee (`Tickets.expected_fee`) and break-even with it, the what-if plugin reading it as `ctx.expectedFee`, and the smallest UI that keeps the app usable: no fee on tiers, a fee amount per tier on the Tickets page, an account per method used in the import review, unknown and mixed methods shown there as problems, a conflict's default refund payer from its order's method (`RemovedTickets.payer`). Left for phase 2: the cancellation form takes the default method's account as an order's payer while it has no order-to-method view. The frozen sample stays v1; a v2 sample is written once the schema settles after phase 4. `regenerated` needed no change: the migration rebuilds each entry with the lines and description the code would write.

2. **Settings UI.**
   - A **Payment methods** section in the event's ticket settings: list, form, aliases, account, default marked and changeable. The default and the last method can't be deleted.
   - The **shop fee** below it: two fields, 0 by default.
   - Tier form without the fee. Manual sale form with a method. Ticket settings without the single account.

   Done, on the Tickets page rather than in the event settings, beside the tiers they price: a **Payment methods** list (fee, booked fees, the default marked) opening a method panel, and a **Shop fee** row opening its own. The manual sale form has **Paid with**, with the method's fee. The cancellation form now shows the right payer for an order: `Tickets.paid_with` gives each order's method per tier, from the latest sheet with it. The tier form's names field is shared with the method form (`NamesField`). Planned shares and tickets per order stay for phase 4.

3. **Import.**
   - Ticket sheet plugin: a **payment column** in `TicketColumns`, empty by default, so the column is not read. It is set and validated like the other column names, and listed among the columns read (R-TKT-17).
   - Ticket API plugin: an optional **Payment** field.
   - Import review: tickets per method, tickets that fell back to the default, unknown payment values to map or create, a mixed-method order listed as a problem, a missing method account blocking the import as it does today.

   Done. The sheet's payment column is read last, after the tier and the order, and its name is checked against both. A ticket API source without a Payment field leaves the method out of the batch, like a sheet without the column. In the review, an unknown payment value is mapped like an unknown tier: **Another name of…** adds it to a method's names, **New method** opens the method form with it and comes back to the review. Tickets per method show when the event has more than one method, and the tickets that fell back to the default when the sheet named a method for some but not all.

4. **Planning.** The expected-fee function and actual mix in the core. The budget estimate kind. Break-even. What-if knobs and the fee step. Tier form figures.

   Done. `Tickets.fee_mix` holds the shares and tickets per order the expected fee comes from: each method's share of the tickets sold and the average tickets per real order (sheet orders with order IDs, and manual sales) once anything has sold, else the planned values; always 1 ticket per order without order IDs. Break-even follows it with no change of its own. The budget estimate is `Estimate::TicketFees`, stored as amount 0 with a `ticket_fees` flag (migration 0003, one added column, so no table rebuild): it applies the expected fee to the tickets and gross the Tickets lines plan for (`Budget.ticket_income`), rounded once. It is allowed on the ticket fees category only, once per event, and skipped when copying into an event that can't have it. Instead of new events getting the line on their own (they start without budget lines), the Budget page offers **Plan fees on ticket income** while ticket income is planned without it, which makes the Ticket fees category if needed. The planned shares and tickets per order are set together in an **Expected fee** panel on the Tickets page, which previews the fee as they are typed; the tier form shows the expected fee, the fee per method and the net per ticket, and each method its rate at the tiers' average price. What if gets `ctx.feeMix` and `ctx.feeRate`: one slider for two methods, one per method for more, a tickets-per-order slider where a fixed fee is charged per order, and a **Fees** bar in the bridge, on the tickets still to sell or, while planning, on the budget's fees on ticket income. The UI repeats the expected-fee rule in `lib/tickets.ts` for figures shown while typing or trying; every kept figure comes from the core. Left: whether the event will have order IDs is known before the first import only to the sheet plugin, so the panel disables the tickets per order once an import without them exists, not before. The frozen sample stays v1 until the schema is released.

5. **Docs.**
   - Requirements:
     - R-TKT-1, 3, 4, 6, 7, 10, 12, 15, 17, R-BUD-1, R-TKT-9
     - a new requirement for payment methods and the shop fee
     - the decisions under "Settled in"
   - Technical design: §3.2 schema, §3.4, §6.3.
   - `features.md`, the manual, the roadmap. A payment column in the association's sheet goes under the roadmap's dependencies, next to the sale date column.
   - `future.md`: the card and PayPal settlements plugin now has methods to book fees against.

   Done. Writing it down turned up two places where the build differs from the decisions above, described as built: a manual sale pays no shop fee (decision 6 says every sold ticket), and the sale form starts with the last sale's method or the default, not the first method without fees.

## Settled

1. **Payment column:** the association's sheet has none today, so the default method is the fallback. The column name is configurable like the others, and its values map to methods the way tier names map to tiers.
2. **Shop fee:** none today, but the shop fee per ticket is built now, at 0 by default.
3. **Presets:** none. The method is required, and every event has a default method (see [Why the method is required](#why-the-method-is-required)).
4. **Order size without order IDs:** fixed at 1, so planning matches what is booked.
