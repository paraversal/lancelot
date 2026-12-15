# Lancelot — Requirements

Status: draft v0.14 · 2026-12-15

## 1. Purpose

Lancelot replaces the Excel sheet used to plan and settle events of a volunteer group. For a single event it must:

1. **Budget** the event in advance using estimated costs.
2. **Record** every real money movement, with receipts attached.
3. **Settle** the event: show the result, show who is owed what, and prove every cent is accounted for.
4. **Reimburse** volunteers who advanced money from their private funds — correctly and without forgetting anyone.

### Non-goals

- Legal, tax or formal bookkeeping compliance (GoBD etc.). There is no audit trail requirement beyond what helps the treasurer.
- Overhead or costs that do not belong to a specific event (settled outside Lancelot).
- Anything spanning multiple events: carried-over profit, cross-event balances, multi-year reports.
- Multi-user access. There is one user: the treasurer.

Mathematical correctness is **not** a non-goal. It is the top priority.

## 2. Guiding principles

- **One event = one isolated world.** An event knows nothing about events before or after it. Money comes in, money goes out, and at the end there is a final balance that stays there forever.
- **Correct by construction.** All money is integer cents. Every transaction balances. All balances are derived from transactions, never stored separately or edited by hand.
- **Fast entry.** Entering an advance with a receipt should take well under a minute.
- **Own your data.** Each event is a single, portable, open-format file.

## 3. Glossary

| Term                    | Meaning                                                                                                                                                                                                                                                                                                                                                                                                                |
| ----------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Event**               | The unit of planning and settlement. Self-contained.                                                                                                                                                                                                                                                                                                                                                                   |
| **Account**             | A place where the event's money sits, or a party the event owes money to or is owed money by.                                                                                                                                                                                                                                                                                                                          |
| **Bank account**        | The bank account of a related association. Most ticket revenue goes here, some invoices are paid from it, and reimbursements are paid out of it. The group does not control it directly.                                                                                                                                                                                                                               |
| **Cash box**            | Physical cash. Persists between events in real life; each event sees only an opening and a closing count. An event can have several cash accounts (e.g. the box and a bar till). Cash in someone's pocket is not a cash account; it is that person holding event money.                                                                                                                                                |
| **Person**              | Someone who advances money, or holds event money (e.g. tickets sold outside the regular channels and paid to their private account), or both. Has bank details. The two amounts net against each other into one balance.                                                                                                                                                                                               |
| **Supplier**            | A business the event buys from on invoice, such as a caterer. An expense it "pays" is an invoice the event has not paid yet: the event owes the supplier until it pays. Has bank details, like a person, but is not on the payout list.                                                                                                                                                                                |
| **Ticket tier**         | A ticket type with a fixed price, e.g. "Early Bird €25".                                                                                                                                                                                                                                                                                                                                                               |
| **Payment method**      | A way tickets are paid, such as PayPal or a bank transfer, with its fee and the account its money arrives in.                                                                                                                                                                                                                                                                                                          |
| **Shop fee**            | What a ticket shop keeps of every ticket it sells, on top of the payment fee.                                                                                                                                                                                                                                                                                                                                          |
| **Ticket sheet**        | The spreadsheet from the association listing tickets sold: an `.ods` file with one sheet and one row per ticket. Its `Ticket` column holds the tier name, and an order ID column identifies the order a ticket belongs to (one order can have several tickets). It also contains personal data that Lancelot does not need. It has no prices and currently no sale dates. It is the source of truth for ticket income. |
| **Cancellation**        | A ticket that was sold and later cancelled, usually detected because it disappeared from the ticket sheet. It carries a **refund percentage** from 0 % to 100 %. The event keeps the rest of the ticket price.                                                                                                                                                                                                         |
| **Import conflict**     | A change in the ticket sheet that needs a decision from the treasurer, e.g. fewer tickets of a tier than in the previous import.                                                                                                                                                                                                                                                                                       |
| **Advance**             | A payment from a person's private funds on behalf of the event. Creates a liability: the event owes the person.                                                                                                                                                                                                                                                                                                        |
| **Reimbursement**       | Paying an advance back to the person. Default source: the Bank account.                                                                                                                                                                                                                                                                                                                                                |
| **Category**            | The kind of income or expense. Every transaction line has one (Tickets, Kitchen, Mobility, Drinks, General, …).                                                                                                                                                                                                                                                                                                        |
| **Budget line**         | A planned income or expense with an estimated amount.                                                                                                                                                                                                                                                                                                                                                                  |
| **Cost centre**         | A sub-area of an event with its own profit and loss, such as Drinks.                                                                                                                                                                                                                                                                                                                                                   |
| **Commission goods**    | Goods taken from a supplier with the right to return unsold units. Only what is kept is paid for.                                                                                                                                                                                                                                                                                                                      |
| **Tally / tally sheet** | A tally mark on a paper list, worth a fixed amount of money (for example 0,50 €), so it doesn't say which drink it was for. Lancelot treats a tally as a product with a donation price and a logged count (§5.9).                                                                                                                                                                                                      |

## 4. Domain model

### 4.1 Double-entry underneath, simple forms on top

Every transaction moves an amount **from** one account **to** another. That makes it impossible for money to appear or disappear, and every balance becomes a derived, checkable number. The user never sees debit and credit. They fill in "who paid, for what, how much".

Account kinds:

| Kind                | Examples                                     | Balance meaning                                                                                                                                                                                   |
| ------------------- | -------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Asset**           | Bank account, cash box                       | Event money sitting there                                                                                                                                                                         |
| **Person**          | One per person involved                      | Net balance. Positive: the event owes the person (advances exceed money held). Negative: the person holds event money and owes it to the event. Advances and held money cancel out automatically. |
| **Supplier**        | One per supplier with invoices               | Net balance. Positive: the event owes the supplier (unpaid invoices). Negative: the supplier was paid more than it invoiced.                                                                      |
| **Income**          | Tickets, Drink donations, General            | Total earned per category                                                                                                                                                                         |
| **Expense**         | Kitchen, Drinks, Deposit, Mobility, Venue, … | Total spent per category                                                                                                                                                                          |
| **Opening balance** | One per event                                | The counterpart for opening counts (e.g. cash box at start)                                                                                                                                       |

How the real flows map onto this:

| Real-world event                                                    | From → To                          |
| ------------------------------------------------------------------- | ---------------------------------- |
| Ticket revenue arrives at the Bank account                          | Income: Tickets → Bank account     |
| Ticket sold outside regular channels, paid to Bob's private account | Income: Tickets → Person: Bob      |
| Bob forwards that money to the Bank account                         | Person: Bob → Bank account         |
| Cash box opening count €80                                          | Opening balance → Cash box         |
| Anna puts €200 of her own money into the cash box                   | Person: Anna → Cash box            |
| Anna pays for food with her own card                                | Person: Anna → Expense: Kitchen    |
| Food bought from the cash box                                       | Cash box → Expense: Kitchen        |
| Venue invoice paid by the association                               | Bank account → Expense: Venue      |
| Anna reimbursed                                                     | Bank account → Person: Anna        |
| Invoice from Metro for food, to be paid later                       | Supplier: Metro → Expense: Kitchen |
| Metro's invoice paid from the Bank account                          | Bank account → Supplier: Metro     |
| Drink donations collected in cash                                   | Income: Drink donations → Cash box |

(Arrows show the direction money moves. The implementation stores signed amounts. The arrows are only for readability.)

Example of netting: Bob received €300 of ticket money and advanced €120 for food. His balance is −€180, so Bob owes the event €180 and no reimbursement is due to him.

### 4.2 Event isolation

- **R-ISO-1** Each event lives in its own file and has no references to other events.
- **R-ISO-2** Asset accounts track only this event's movements, plus an optional opening balance. The Bank account's real total balance is irrelevant and never entered.
- **R-ISO-3** Every **cash** account gets an **opening count** at the start and a **closing count** at the end of the event. The difference between the closing count and the computed balance is shown as a discrepancy. A bank account can be counted too, but need not be. An asset account can be marked **net movement** (default: the Bank account, see R-ISO-2): its counts and statements then leave out opening counts.
- **R-ISO-4** Convenience features may _copy_ data from another event file into a new one (a budget template, person details). After copying, the files are independent.

## 5. Functional requirements

### 5.1 Event

- **R-EVT-1** Create an event: name, currency, date range, location, notes. The currency is fixed from then on.
- **R-EVT-2** An event is either **open** or **closed**. A closed event is read-only. Closing (R-SET-7) and reopening are explicit actions and are recorded in the change log. There are no other states: the dates show where an event stands.
- **R-EVT-3** Create a new event from an existing one as a template. This copies accounts, categories, cost centres, budget lines and persons, but no transactions.
- **R-EVT-4** Event settings include the **default reimbursement account** (initially the first bank account, or else the first account).

### 5.2 Accounts

- **R-ACC-1** Configurable asset accounts per event, each either **bank** or **cash**. A new event needs at least one, named when it is created unless a template brings its own (R-EVT-3). They are added, renamed and switched between bank and cash in Settings. A bank account starts out counting net movement only (R-ISO-2). Money in persons' private bank accounts is not an asset account. It is tracked through the person's balance (§4.1).
- **R-ACC-2** Configurable income and expense categories. Defaults: income Tickets, General; expenses Kitchen, Mobility, Venue, Tech, General. The drinks plugin's setup adds Drink donations, Drinks and Deposit (§5.9).
- **R-ACC-3** Every account shows its derived balance and its transaction history.
- **R-ACC-4** **Reconciliation checkpoints**: the user enters "statement shows X on date D" for an asset account. Lancelot flags any mismatch with the computed balance at D. On a net-movement account this compares the net movement for the event, not the absolute balance.

### 5.3 Transactions

- **R-TX-1** Fields: date, amount, source account, one or more destination lines (account/category, amount, optional budget line, optional cost centre), description, counterparty (free text: shop or supplier), attachments, notes.
- **R-TX-2** **Split transactions.** One receipt can cover several categories, and the lines must sum exactly to the total.
- **R-TX-3** **Typed entry forms** for the common cases, so the treasurer never has to think about accounts:
  - _Expense_: who paid (an asset account or a person), what for, and how much.
  - _Income_: which category, where it arrived, and how much.
  - _Transfer_: from any account to any other: asset accounts, people and categories. A → B: 50 € means A is owed 50 € and B owes 50 €, and B's later 50 € expense brings B back to zero. Only the opening account is left out; it belongs to opening counts.
  - _Reimbursement_: which person and from which account (pre-filled with the default). The amount is pre-filled with the person's positive net balance.
- **R-TX-4** Reimbursements and repayments settle a person's **net balance**, not individual advances. Partial payments are possible.
- **R-TX-5** Each person shows a status: **owed by event / owes event / settled**, derived from the net balance.
- **R-TX-6** Transactions are editable until the event is Closed. Every create, edit and delete is written to a per-event change log (timestamp, before and after values).
- **R-TX-7** The ledger can be grouped **by day** or **by category**. Grouped by category, each category is a header with its total, and a split transaction appears under each of its categories with that line's amount.

### 5.4 Attachments

- **R-ATT-1** Zero or more attachments per transaction. Formats: PNG, JPG, HEIC, PDF, plus any other file stored as-is.
- **R-ATT-2** Attachments are stored **inside the event file**, so the file stays self-contained.
- **R-ATT-3** Preview in the app, and open or export the original.
- **R-ATT-4** A list of expense transactions that have no attachment ("missing receipts").
- **R-ATT-5** Drag-and-drop a file onto the app to start a new transaction with the file attached.

### 5.5 Budget (plan vs actual)

- **R-BUD-1** Budget lines per event: category, optional cost centre, description, and the estimate, either as an amount or as quantity × unit price, where the quantity can scale with assumptions (R-BUD-6). One line on the Ticket fees category can instead take **fees on ticket income**: the expected fee (R-TKT-9) on the tickets and money that the ticket income lines plan for, rounded once. A line planned as quantity × unit price gives its own count; one planned as an amount counts as that amount divided by the tiers' average price. The Budget page offers such a line while ticket income is planned without one.
- **R-BUD-2** Actual transaction lines can be linked to a budget line (many-to-one), which must be of the line's category. The entry form offers every budget line of its kind, and choosing one from another category changes the line's category.
- **R-BUD-3** A plan-vs-actual view per line, per category, per cost centre and in total.
- **R-BUD-4** A **forecast** result: for each budget line, use the actual amount if it is marked complete, otherwise the cautious one of the estimate and the actual so far: the larger for an expense line, the smaller for an income line. Unbudgeted actuals are added on top. The view shows how far the forecast is from the plan and the lines furthest from it.
- **R-BUD-5** Budget lines are planning data only and never affect real balances.
- **R-BUD-6** **Assumptions** per event: named whole numbers the budget is planned on, such as the guests or days expected. A quantity estimate can be multiplied by one or more of them, each at most once, and follows their values; the forecast (R-BUD-4) uses the resulting estimate. An assumption a budget line uses can't be deleted. A template brings its assumptions, and copying a budget matches them by name, adding the missing ones. Like budget lines, they are planning data only (R-BUD-5).

### 5.6 Ticket sales

- **R-TKT-1** **Ticket tiers** per event: name, price, and an optional quota. They are stored in the event file and copied by templates (R-EVT-3). This is the tier→price mapping that the ticket sheet lacks. Fees belong to payment methods, not tiers (R-TKT-20).
- **R-TKT-2** Each tier has a list of **aliases**: the exact names used for it in the ticket sheet.
- **R-TKT-3** **Import the ticket sheet.** The primary format is `.ods`; `.xlsx` and `.csv` are also supported because the parser handles them for free. By default the first sheet is read and each row counts as one ticket. The tier comes from the `Ticket` column and the order from the `Order ID` column. The column names can be changed in the import settings (tier column, order ID column), in case the association's format changes. An optional **payment column** names how each ticket was paid (R-TKT-20). It has no name by default and is then not read. A sheet without order IDs is read without the order ID column (**Rows have an order ID** off); its changes are then found per tier (R-TKT-12). An event's imports all have order IDs or none do: the setting is fixed while there are imports with tickets, and a batch of the other kind is refused, from any source. A sale date column follows once it is read (R-TKT-8). The account each payment method's money arrives in is set on the method or in the import's review; it is needed only to import. These settings are saved in the event and copied by templates. Reading the sheet is the built-in **Ticket sheet** plugin, switched in Settings → Plugins; the **Ticket API** plugin pulls them from a data source instead (technical design §10), without order IDs when the source's Order field is left blank and with the payment method when it has a Payment field, and every import goes through the same review. Off, imports already made still count and manual sales still work.
- **R-TKT-19** Tickets are **optional** per event, switched in Settings. Off hides the Tickets page and the Overview block, and removes the ticket categories; a category something refers to stays as an ordinary one. It is refused while the event has tiers. Off also removes the payment methods, and on starts with a new default one. Templates copy the switch.
- **R-TKT-4** Tier names in the sheet that match no tier or alias, and payment values that match no method or alias, **block the import** until the user maps them: to an existing one, which gains an alias, or to a new one. An order with tickets paid two ways blocks it too, as does a tier paid two ways in a sheet without order IDs. Rows are never silently skipped. Rows that cannot be parsed are listed. The review shows the tickets per method, and how many fell back to the default because their row names none.
- **R-TKT-5** **Re-import** an updated sheet: this replaces the previous import and shows a preview of what changed (e.g. "+14 Regular, −2 Early Bird") before confirming. For traceability, each import records the file name and a SHA-256 hash of the file, or for a pull the data source's label and a hash of the rows, along with the extracted rows. The file itself is **not** stored (R-TKT-17). Removed tickets create import conflicts (R-TKT-12).
- **R-TKT-6** Imported sales generate ticket income: one transaction per **payment method**, worth the sum of count × tier price (gross), on the method's account. Its description lists the tickets per tier, and names the method when the event has more than one. If there are fees, the same transaction includes a line `Expense: Ticket fees` for them, so that account receives the net. These transactions are marked _imported_, cannot be edited by hand, and are regenerated on re-import.
- **R-TKT-7** Tickets sold outside the regular channels are entered manually (tier, count, the account or person who received the money, the payment method, and an optional free-text reference). They generate `Income: Tickets → that account or person`, less the method's fee as `Expense: Ticket fees`, and count towards the same statistics. A sale is one payment and pays no shop fee. The form starts with the last sale's method, or the default. Manual sales never appear in the ticket sheet, so they never cause import conflicts.
- **R-TKT-8** **Sales statistics:** tickets sold over time (cumulative, per tier and in total), revenue over time, cancellations, and sold vs quota per tier.
  - **Now:** the sheet has no sale dates. Every import is stored as a **snapshot** of the counts per tier, dated with the import date. The user can change that date, e.g. when importing an older file after the fact. Imports count in the order of their dates: the one with the latest date is the current sheet, and an older file only adds to the curve. The time series is built from the snapshots, so regular re-imports produce a sales curve.
  - **Quota:** a cancelled ticket frees its place, whatever the refund, even if the order stays in the sheet. It still counts as sold for the money (R-TKT-15).
  - **Later:** if the association adds a sale date column, it can be configured in the import settings (R-TKT-3), and the statistics then use real sale dates. The design must keep this a configuration change: the statistics read from one "sales over time" source, which is fed either by snapshots or by per-row dates.
- **R-TKT-9** **Profitability:** current net ticket revenue against the forecast costs (R-BUD-4), giving a projected result. **Break-even** is shown as the exact amount missing, with about how many additional tickets close it at the average net price sold so far, or, while nothing has sold, at the average over the tiers of price minus expected fee, and how many it takes per tier. When the estimate exceeds the places left, it says so. Without tiers, the page offers to add one.
  - The **expected fee** on a ticket still to sell is the shop fee plus each method's fee weighted by its share of tickets, with a fixed fee per order spread over the average tickets per order. Once tickets have sold, the shares and the order size are those of what sold; before that, the planned ones. Without order IDs the order size is 1, because that is how the fees are booked. A free ticket pays none. It is planning data only (R-BUD-5).
- **R-TKT-10** **Fees:** a ticket's fees are its payment method's fee plus the shop fee (R-TKT-20), all rounded half-up to the cent. Both are a fixed amount and a percentage of the gross price, entered with up to two decimals (e.g. `2,99`) and stored in basis points (`299`).
  - A method **charged per order** takes `fixed + percentage of the order's gross`, once per order. The percentage is taken from the gross, never after the fixed fee. An order spanning tiers shares the fee out over them by their gross.
  - A method **charged per ticket** takes `fixed + percentage of the price` on every ticket. So does a method charged per order when the sheet has no order IDs, where every ticket counts as its own payment. That is cautious: the booked fees can then be above the provider's statement.
  - The **shop fee** is per ticket, on tickets from the sheet only.
  - A ticket that costs nothing pays no fee.
- **R-TKT-11** The ticket sheet is the **source of truth** for ticket income. There is no separate reconciliation of ticket income against amounts reported by the association. Cancellations (R-TKT-12…15) are the treasurer's documented interpretation of changes to the sheet.

#### Payment methods and the shop fee

- **R-TKT-20** An event with tickets has at least one **payment method**: a name, aliases (the values the payment column writes for it, matched like tier aliases, R-TKT-2), a fixed fee, a percentage, whether the fee is charged per order or per ticket, the asset account its money arrives in, and a planned share of the tickets (R-BUD-5). One method is the **default**, for tickets the sheet names none for, so no ticket is ever without a method. A new event starts with one called `Default`, without fees. Changing the default applies to the next import. The default and methods something was paid with can't be deleted.
  - The event also has a **shop fee** per ticket, a fixed amount and a percentage, both 0 by default, and the planned tickets per order.
  - Templates copy the methods, the default, the shop fee and the planned values (R-EVT-3).

#### Cancellations and refunds

- **R-TKT-12** **Detecting changes by order ID.** Each import is compared with the previous one per **(order ID, tier)**. That pair is the key, and its value is the number of tickets.
  - **Removed:** an order disappeared, or one of its tiers has fewer tickets than before. This creates an **import conflict**, e.g. "Order 4711: 2 × Regular removed".
  - **Added:** new orders, or more tickets in an existing order. These are imported normally and listed in the preview.
  - **Changed payment method:** no conflict. The order follows the latest sheet, and its fee and the account its money arrives in follow with it. An order that left the sheet keeps the method it last had.
  - **Changed tier:** an order whose tickets moved from one tier to another (e.g. an upgrade) shows up as one removal plus one addition. The conflict view groups them by order, so they can be resolved together, normally as a correction.
  - Removals are detected exactly, even when other tickets of the same tier are sold in the meantime.
  - **Without order IDs** (R-TKT-3), all of a tier's tickets count as one order of the sheet, so the key is the tier. A tier with fewer tickets than it ever had is a conflict, e.g. "Sheet: 2 × Regular removed". A ticket cancelled and another sold in the same tier between two imports cancel out and can't be seen, and a changed tier is a removal on its own. The import review says so.
- **R-TKT-13** **Resolving a conflict.** Conflicts are listed in a dedicated place (a ticket conflicts view, with a badge in the navigation), grouped by order. Each conflict is resolved, wholly or split into parts, as one of:
  - **Cancellation with refund**: a refund percentage from 0 % to 100 % (default 100 %), a date and a note. 0 % means the ticket was cancelled but the event keeps the whole price.
  - **Match to an existing cancellation** that was already recorded manually (R-TKT-14).
  - **Correction**: the ticket was never really sold, e.g. a data error in the sheet. It produces no income and no refund.
- **R-TKT-14** **Manual cancellations.** A cancellation (tier, count, refund %, date, note) can also be recorded without a sheet change. It references either an **order ID** from the sheet (e.g. a partial refund agreed after a deadline while the order stays in the sheet), a tier of the sheet when it has no order IDs, or a **manual sale** (R-TKT-7). When a sheet order with a manual cancellation later disappears, its conflict is matched to that cancellation automatically and only needs to be confirmed, so it is not counted twice.
- **R-TKT-15** **Calculating ticket money per tier**, all in integer cents:
  - **Sold count** = current sheet count + cancelled tickets that are no longer in the sheet.
  - **Gross income** = sold count × price.
  - **Refunds** = Σ over cancellations of count × per-ticket refund, where the per-ticket refund is price × refund % rounded half-up to the cent. They are booked as `Income: Ticket refunds` (negative income).
  - **Who pays the refund:** by default the account that received the money. That is the **account of the order's payment method** for tickets from the sheet, and the **account or person** recorded on the sale for manual sales (R-TKT-7). A refund from a person reduces the event money they hold, so it nets into their balance (§4.1). The payer can be overridden per cancellation, e.g. to the cash box.
  - **Fees** follow R-TKT-10 on the sold tickets. They are **not refunded** on cancelled tickets: the provider keeps them. An order with no sold tickets left, all corrected, pays nothing.
  - Corrections reduce neither the sold count nor anything else. They simply leave the ticket out.
- **R-TKT-16** Until a conflict is resolved, the removed tickets are treated as **not sold** (the sheet is the source of truth), and every ticket total shows a warning that there are unresolved conflicts.

#### Data minimisation

- **R-TKT-17** The ticket import reads **only** the configured columns: tier, order ID unless the sheet has none, payment method if a column is named for it, and sale date once it exists. All other columns (names, e-mail addresses, …) are neither parsed into the event nor stored, and the original file is not embedded. The import dialog states which columns are read.
- **R-TKT-18** Order IDs are the only buyer-related data in the event file, and a sheet without them leaves none. Nothing in Lancelot links an order ID to a person's identity. Manual sales and cancellations hold only what the treasurer types in.

### 5.7 Persons

- **R-PER-1** Per event: name, reimbursement method, contact, notes. The method is a bank transfer (account holder, IBAN, optional BIC) or another way, in free text, such as a PayPal address or cash.
- **R-PER-2** Validate the IBAN checksum and format on entry.
- **R-PER-3** **Person overview:** per person, the total advanced, total money held, payments made (reimbursements and repayments) and the net balance, with a drill-down to each underlying transaction and its receipts.
- **R-PER-4** **Payout list** for the association's treasurer, exported as PDF and CSV. It includes every person with a positive net balance: reimbursement method, net amount, for a bank transfer the account holder and a suggested payment reference, and the itemised advances and held money as an optional appendix.
- **R-PER-7** A **repayment list** of persons with a negative net balance (they owe the event), showing the amount and the target account (default: the Bank account).
- **R-PER-5** After the payout list has been paid, the user can record the reimbursements of the people they tick in one action, from one account. Nobody starts ticked, and all can be ticked or unticked at once; each name and IBAN copies on a click. Someone with no method can't be included.
- **R-PER-6** Optional, later: export the payout list as SEPA pain.001 XML for batch upload.

#### Suppliers and unpaid invoices

- **R-SUP-1** Per event: suppliers with the same details as a person (R-PER-1), added on the People page or from the expense form. They are listed apart from people and are not on the payout or repayment lists.
- **R-SUP-2** An expense can be entered as **not paid yet**: a supplier pays it, and it can carry a due date. It counts as an expense from its own date, so the result and the budget include it straight away.
- **R-SUP-3** Paying a supplier is a settle (R-TX-4). Payments pay the supplier's oldest invoices first, so an invoice is open until everything before it is paid. Per supplier: what it invoiced, what was paid, what is still unpaid, and each open invoice with its due date.
- **R-SUP-4** The Overview shows how many invoices are unpaid, what is still open of them and how many are past their due date, with a way to pay them. Where the money is shows the unpaid invoices, and any credit with a supplier, so the total still equals the result.

### 5.8 Cost centres

- **R-CC-1** Any transaction line or budget line can be tagged with a cost centre. Each cost centre has its own P&L: income minus expenses tagged to it. Each has its own page, listed in the sidebar under the pages: income, expenses, result and the tagged lines.
- **R-CC-2** A new event has no cost centres. Plugins can add sections to a cost centre's page (technical design §10).

### 5.9 Stock and sales (built-in plugin)

The plugin is called **Stock and sales**. It is optional: Settings → Plugins switches it per event, and it shows in a frame marked as a plugin. It can be attached to any cost centre, for drinks or any other goods from a supplier. Its settings can also add a new cost centre by name, with an income and an expense category of that name and a Deposit category. Everything below is informational: it never creates transactions, and an event settles the same without it, because the real money is what was actually collected.

- **R-DRK-1** Each cost centre's goods are either **on commission** or **bought outright**. On commission, the supplier bills after the return, so the cost is normally one invoice for the units not returned. Bought outright, nothing goes back: everything taken is billed, and there is no returned count. Settings from before this choice count as on commission.
- **R-DRK-2** A returnable deposit is recorded as its own expense category, which is optional: the Supplier panel can name one or leave it empty. It only occurs for goods that could not be returned, for example because only full crates can be returned. Deposit on goods that were sold and returned as empties is not tracked.
- **R-DRK-3** Revenue from the goods is recorded as income on the cost centre, such as `Drinks income`, wherever it was collected (cash box, held account, Bank account).
- **R-DRK-4** The cost centre's page shows cost, revenue and the result (R-CC-1). That result includes everything billed, also what is left over.
- **R-DRK-5** Optional records per product: cost per unit without deposit, donation per unit, units taken, returned and left over, and units logged. `Billed = taken − returned` (on commission) or `taken` (bought outright), `gone = billed − left over`, `unaccounted = gone − logged`. A blank left over counts as zero. Unaccounted is not proof of dishonesty: it can also be what the crew used, or breakage.
- **R-DRK-6** `Logged = imported + typed in`, never below zero. The typed-in part may be negative, for a correction. A sales import replaces only the imported part. It pulls from the data source set up for its cost centre in Settings → Plugins (technical design §10), so each cost centre can pull from a different provider, shows the changes first, and a name that matches no product blocks it until it is mapped, which is remembered. Importing from a file is not built yet.
- **R-DRK-7** **Expected donations** are logged × donation per unit, shown against the income actually collected. A paper list is one product, `Tally`, with its value as the donation, no stock and only a logged count. Expected donations still work; the other products show no logged figure and no unaccounted figure.
- **R-DRK-8** **Invoice check:** the expenses tagged to the cost centre whose counterparty is the supplier, without the deposit, against the billed cost. "Book invoice" opens the normal expense form, pre-filled. Without a supplier it asks for one and goes straight on.
- **R-DRK-9** Cost per unit is the cost of what is gone per unit gone, so left-over stock doesn't count.

### 5.10 Settlement report

- **R-SET-1** Per event: income by category, expenses by category, result.
- **R-SET-2** Plan vs actual summary.
- **R-SET-3** P&L per cost centre.
- **R-SET-4** **Final balance:** the balance per asset account (Bank account net movement, and the cash box with its closing count and any discrepancy). This is the event's final state.
- **R-SET-5** **Open items:** persons with a non-zero net balance (in either direction), unpaid invoices, suppliers paid more than they invoiced, missing receipts, unresolved reconciliation mismatches, and unresolved ticket import conflicts.
- **R-SET-6** Export as PDF (human-readable, with the receipts) and CSV (raw transactions, one row per line).
- **R-SET-7** An event can only move to **Closed** when there are no open items. Each blocker can be overridden explicitly with a note. After reopening, the notes are kept and fill in the items that still match when the event is closed again.
- **R-SET-8** Once an event is closed, Lancelot shows its final balance indefinitely. What happens to the money afterwards (e.g. moving cash or surplus elsewhere) is outside Lancelot's scope and is not modelled.

## 6. Correctness requirements

- **R-COR-1** Amounts are stored and computed as **integer cents** (`i64`). No floating point anywhere in the money path, including the UI.
- **R-COR-2** Every transaction balances to exactly zero. This is enforced when a transaction is built, before each commit by reading the write back, and whenever a file is loaded. The database's column checks stay; it has no trigger for it.
- **R-COR-3** Splitting rule: when an amount is divided (e.g. quantity × unit price, or splitting equally), the remainder cents go to the first lines. Percentages (fees) are computed in integer arithmetic and rounded half-up (R-TKT-10); a fee on an order is split over its tiers by their gross. The rules are deterministic and documented.
- **R-COR-4** All balances and reports are derived from transactions. No cached totals unless they are verified on load.
- **R-COR-5** An **integrity check** runs on every open and save, and on demand: every transaction balances, no line points to a missing account, and attachments are intact (by hash). Failures are shown prominently. A person who was reimbursed or repaid past a zero balance is a warning, not a failure, because corrections happen.
- **R-COR-6** All calculation logic lives in a single core module with extensive unit tests and property-based tests (e.g. "for any sequence of valid transactions, the sum of all account balances is 0").
- **R-COR-7** One currency per event, with no conversion: EUR, USD, GBP or CHF. Amounts are whole numbers of the smallest unit.

## 7. Non-functional requirements

- **R-NF-1** Local desktop application. Primary platform macOS, with Windows and Linux possible.
- **R-NF-2** Fast: the app starts in under 1 second, and every interaction responds instantly at expected data sizes (≈ 40–100 transactions and ≈ 100 attachments per event).
- **R-NF-3** Works fully offline. Pulling from a data source is the only use of the network: it is optional, and a failed pull changes nothing.
- **R-NF-4** The event file is a single file in an open format, readable without Lancelot.
- **R-NF-5** Automatic backup: keep the last N versions of each event file next to it, or in an app data directory.
- **R-NF-6** UI language: English. The **number and date format** is a user setting (app-wide, not per event). Options: `1.234,56 €` / `31.12.2026`, or `€1,234.56` / `2026-12-31`. The default follows the OS locale.
- **R-NF-7** Keyboard-friendly entry for the treasurer, which matters when entering a stack of receipts.
- **R-NF-8** **Lenient amount input.** Amount fields accept both formats regardless of the display setting, as long as the input is unambiguous:
  - The last `.` or `,` followed by 1–2 digits is the decimal separator: `12,5` = `12.5` = €12.50, and `1.234,56` = `1,234.56` = €1,234.56.
  - Any other separators are thousands separators and must form correct groups of three. `1.23.4` is rejected.
  - More than two decimals are rejected; nothing is silently rounded.
  - **Ambiguous case:** a single separator followed by exactly three digits (`1.234`, `1,234`) is read according to the user's format setting, and the hint below says so.
  - The field always shows a live preview of the interpreted value (e.g. "= €1,234.00") before it is committed. Invalid input is flagged and cannot be saved.
  - The currency sign and spaces are ignored. A leading `-` is allowed only where negative amounts make sense.
  - **Sums:** a field also adds up what is typed into it with `+` and `-`, such as `1,29+1,49`, and previews the total. The sum stays on show until the field is reset, but only the total is saved. A sign at the end is ignored, and only the total has to be allowed in that field, so `10-2` is fine where negative amounts aren't.
- **R-NF-9** **Appearance** is a user setting (app-wide, not per event): System, Light or Dark, following the system by default. Printing stays light.

## 8. Proposed architecture

**Tauri 2 + SvelteKit (static SPA) + Rust core + SQLite** fits well:

| Layer        | Choice                                                                                                      | Why                                                                                                     |
| ------------ | ----------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------- |
| Shell        | **Tauri 2**                                                                                                 | Small binary, fast start, native file dialogs and drag-and-drop. Much lighter than Electron.            |
| UI           | **SvelteKit** with `adapter-static` (SPA mode), TypeScript                                                  | Fast, little boilerplate, a good fit for form-heavy UIs. No SSR is needed in a desktop shell.           |
| Domain core  | **Rust crate** (`lancelot-core`), independent of Tauri                                                      | All money logic in one strongly typed, testable place. The UI only displays results and sends commands. |
| Storage      | **SQLite**, one `.lancelot` file per event, attachments as BLOBs                                            | One portable file, transactional writes, open format, trivial backup.                                   |
| Money type   | `Cents(i64)` newtype in Rust. Crosses the IPC boundary as an integer, formatted for display in the UI only. | Rules out float errors by construction.                                                                 |
| PDF export   | The webview's print dialog, with `typst` as an option for the polished report (M13)                         | Decided in the [technical design](technical-design.md).                                                 |
| Sales log    | The drinks plugin, pulling from a data source; a file import when the app's export is known                 | R-DRK-6. Only per-product totals are kept, so the file doesn't record who drank what.                   |
| Excel import | `calamine` crate in Rust (reads .xlsx/.xls/.ods)                                                            | Pure Rust, read-only, no Office installation needed.                                                    |
| Charts       | Hand-written SVG components, no library                                                                     | The design needs only simple bars. Decided in the [technical design](technical-design.md).              |

Alternatives considered:

- **Electron**: heavier, and the money logic would live in JS.
- **Pure native (SwiftUI)**: macOS only.
- **Pure Rust UI (egui/iced)**: less polished for form-heavy, document-like UIs.

The Tauri approach has one real cost: the IPC boundary between Svelte and Rust. It is acceptable if the commands are coarse-grained (e.g. `create_transaction(dto) -> Result<EventSnapshot>`).

## 9. Phasing

1. **MVP**: event file, accounts, typed transaction entry with splits, attachments, persons with IBAN and netting, reimbursements and repayments, person overview, payout list, settlement report, integrity check. Ticket income is entered manually.
2. **Phase 2**: ticket tiers and ticket sheet import, budget and forecast, sales statistics and profitability, cost centres and Drinks P&L, per-product drink records (now the drinks plugin), reconciliation checkpoints, templates from previous events.
3. **Phase 3**: drink sales import from a file, SEPA XML export, polished PDF reports.

## 10. Remaining open points

These do not block the start. They can be settled during design:

1. **Sale dates** (pending, with the association): if the sheet gains a purchase date column, switch R-TKT-8 to real dates.
2. **Fee refunds** are assumed not to happen (R-TKT-15), which matches PayPal today. Revisit if a provider gives fees back.

Settled in v0.4: ticket sheet format (`.ods`, `Ticket` column), fees (per-tier percentage, default 0), sheet as source of truth, manual entry of association-paid invoices, and the number format as a user setting with lenient input.
Settled in v0.5: import-date snapshots for the sales chart, and cancellations with flexible refund percentages resolved from import conflicts.
Settled in v0.6: change detection by order ID, data minimisation for the ticket sheet, fees not refunded, and refunds paid by whoever received the money (association or person), overridable.
Settled in v0.8: no Planning/Running/Settling states, only open and closed; new default categories; the ledger grouped by day or by category.
Settled in v0.14: fees per payment method instead of per tier ([plan](plans/payment-methods.md)), with a required default method because the association's sheet has no payment column; a shop fee, 0 today; no presets for providers; and an order size of 1 without order IDs, so planning matches what is booked.
