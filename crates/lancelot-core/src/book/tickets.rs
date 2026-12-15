//! The book's ticket commands (requirements §5.6) and the income they generate.

use std::collections::BTreeMap;

use time::{Date, OffsetDateTime};

use super::{Book, NextIds, clean};
use crate::error::DomainError;
use crate::model::{
    Account, AccountId, AccountKind, BudgetLine, BudgetLineDraft, BudgetLineId, CancellationId,
    Estimate, ImportId, Line, ManualSaleId, MethodId, Origin, Role, TierId, Txn, TxnId, TxnKind,
};
use crate::money::{BP_FULL, Cents};
use crate::payments::{
    ChargedPer, PaymentMethod, PaymentMethodDraft, ShopFee, clean_method, clean_shop_fee,
};
use crate::sales::Profitability;
use crate::tickets::{
    self, BatchTicket, Cancellation, CancellationDraft, CancellationEdit, CancellationSource,
    ImportDeletion, ImportPreview, ManualSale, ManualSaleDraft, Pricing, RefundTerms, Resolution,
    TicketBatch, TicketImport, TicketSettings, Tickets, Tier, TierDraft, clean_tier, default_payer,
    methods_of, most_ever, sale_fees,
};

/// The name of the income category of tickets.
const TICKETS: &str = "Tickets";
/// The name of the fee category when the first fee needs one.
const TICKET_FEES: &str = "Ticket fees";
/// The name of the refund category when the first refund needs one.
const TICKET_REFUNDS: &str = "Ticket refunds";
/// The name of the payment method every event starts with.
const DEFAULT_METHOD: &str = "Default";

/// Whether tickets of one kind can't join imports of the other: with order IDs and without.
fn differs(batch: Option<bool>, event: Option<bool>) -> bool {
    matches!((batch, event), (Some(a), Some(b)) if a != b)
}

impl Book {
    // --- reading -------------------------------------------------------------------------

    pub fn tiers(&self) -> impl Iterator<Item = &Tier> {
        self.tiers.values()
    }

    pub fn tier(&self, id: TierId) -> Option<&Tier> {
        self.tiers.get(&id)
    }

    /// Oldest first.
    pub fn ticket_imports(&self) -> impl Iterator<Item = &TicketImport> {
        self.imports.values()
    }

    /// The import the ticket income comes from: the one with the latest date.
    pub fn latest_import(&self) -> Option<&TicketImport> {
        tickets::by_date(&self.imports).last().copied()
    }

    pub fn manual_sales(&self) -> impl Iterator<Item = &ManualSale> {
        self.manual_sales.values()
    }

    /// Cancellations and corrections, oldest first.
    pub fn cancellations(&self) -> impl Iterator<Item = &Cancellation> {
        self.cancellations.values()
    }

    /// Whether the event sells tickets, its default payment method and the shop fee.
    pub fn ticket_settings(&self) -> TicketSettings {
        self.ticket_settings
    }

    /// In creation order.
    pub fn payment_methods(&self) -> impl Iterator<Item = &PaymentMethod> {
        self.methods.values()
    }

    pub fn payment_method(&self, id: MethodId) -> Option<&PaymentMethod> {
        self.methods.get(&id)
    }

    /// Ticket figures, always up to date.
    pub fn tickets(&self) -> &Tickets {
        &self.tickets
    }

    /// The projected result and break-even (R-TKT-9), once there is a budget and while the event
    /// is open.
    pub fn profitability(&self) -> Option<Profitability> {
        self.profitability
            .clone()
            .filter(|_| self.event.closed_at.is_none())
    }

    // --- tiers and settings --------------------------------------------------------------

    /// Adds a ticket tier (R-TKT-1, R-TKT-2, R-TKT-10).
    pub fn add_tier(&mut self, draft: TierDraft) -> Result<TierId, DomainError> {
        self.change(|book| {
            if !book.ticket_settings.enabled {
                return Err(DomainError::TicketsOff);
            }
            let draft = clean_tier(draft, None, &book.tiers)?;
            let id = TierId(book.next.tier);
            book.next.tier += 1;
            book.tiers.insert(id, Tier { id, draft });
            Ok(id)
        })
    }

    /// Changes a tier. Its ticket income follows, e.g. with a new price.
    pub fn update_tier(&mut self, id: TierId, draft: TierDraft) -> Result<(), DomainError> {
        self.change(|book| {
            if !book.tiers.contains_key(&id) {
                return Err(DomainError::UnknownTier);
            }
            let draft = clean_tier(draft, Some(id), &book.tiers)?;
            book.tiers.insert(id, Tier { id, draft });
            Ok(())
        })
    }

    /// Deletes a tier that no import and no manual sale uses.
    pub fn delete_tier(&mut self, id: TierId) -> Result<Tier, DomainError> {
        self.change(|book| {
            let imported = book
                .imports
                .values()
                .flat_map(|i| &i.orders)
                .any(|o| o.tier == id);
            let sold = book.manual_sales.values().any(|s| s.draft.tier == id);
            if imported || sold {
                return Err(DomainError::TierInUse);
            }
            book.tiers.remove(&id).ok_or(DomainError::UnknownTier)
        })
    }

    /// Switches tickets on or off for this event. Off is refused while there are tiers, and it takes
    /// the ticket categories along: one that something refers to stays as an ordinary category, so
    /// no figure changes. On, the sheet's money starts out arriving where reimbursements come from.
    pub fn set_tickets_enabled(&mut self, enabled: bool) -> Result<(), DomainError> {
        self.change(|book| {
            if enabled == book.ticket_settings.enabled {
                return Ok(());
            }
            if enabled {
                book.ticket_settings.enabled = true;
                book.insert_default_method(book.event.default_reimbursement_account);
                book.ticket_category(Role::Tickets, AccountKind::Income, TICKETS);
                return Ok(());
            }
            if !book.tiers.is_empty() {
                return Err(DomainError::TicketsInUse);
            }
            book.ticket_settings.enabled = false;
            book.ticket_settings.default_method = None;
            book.methods.clear();
            let categories: Vec<AccountId> = book
                .accounts
                .values()
                .filter(|a| a.role.is_some())
                .map(|a| a.id)
                .collect();
            for id in categories {
                if book.category_in_use(id) {
                    if let Some(a) = book.accounts.get_mut(&id) {
                        a.role = None;
                    }
                } else {
                    book.accounts.remove(&id);
                }
            }
            Ok(())
        })
    }

    /// A payment method called "Default", without fees, whose money arrives in `account`: what
    /// an event with tickets starts with. Becomes the default.
    pub(super) fn insert_default_method(&mut self, account: AccountId) {
        let id = MethodId(self.next.method);
        self.next.method += 1;
        let draft = PaymentMethodDraft {
            name: DEFAULT_METHOD.into(),
            aliases: Vec::new(),
            fixed: Cents::ZERO,
            fee_bp: 0,
            charged_per: ChargedPer::Order,
            account: Some(account),
            planned_bp: 0,
        };
        self.methods.insert(id, PaymentMethod { id, draft });
        self.ticket_settings.default_method = Some(id);
    }

    // --- payment methods -----------------------------------------------------------------

    /// Adds a payment method. The ticket income of what is paid with it follows.
    pub fn add_payment_method(
        &mut self,
        draft: PaymentMethodDraft,
    ) -> Result<MethodId, DomainError> {
        self.change(|book| {
            if !book.ticket_settings.enabled {
                return Err(DomainError::TicketsOff);
            }
            let draft = clean_method(draft, None, &book.methods, &book.accounts)?;
            let id = MethodId(book.next.method);
            book.next.method += 1;
            book.methods.insert(id, PaymentMethod { id, draft });
            Ok(id)
        })
    }

    /// Changes a payment method: its fees and account change the income of everything paid
    /// with it. A method something was paid with keeps an account.
    pub fn update_payment_method(
        &mut self,
        id: MethodId,
        draft: PaymentMethodDraft,
    ) -> Result<(), DomainError> {
        self.change(|book| {
            if !book.methods.contains_key(&id) {
                return Err(DomainError::UnknownMethod);
            }
            let draft = clean_method(draft, Some(id), &book.methods, &book.accounts)?;
            if draft.account.is_none() && book.imported_with(id) {
                return Err(DomainError::NoTicketAccount);
            }
            book.methods.insert(id, PaymentMethod { id, draft });
            Ok(())
        })
    }

    /// Deletes a payment method nothing was paid with. The default can't go.
    pub fn delete_payment_method(&mut self, id: MethodId) -> Result<PaymentMethod, DomainError> {
        self.change(|book| {
            if book.ticket_settings.default_method == Some(id) {
                return Err(DomainError::DefaultMethod);
            }
            if book.imported_with(id) || book.manual_sales.values().any(|s| s.draft.method == id) {
                return Err(DomainError::MethodInUse);
            }
            book.methods.remove(&id).ok_or(DomainError::UnknownMethod)
        })
    }

    /// Makes a method the default for tickets the sheet gives none for. Imports already made
    /// keep the methods they were read with.
    pub fn set_default_method(&mut self, id: MethodId) -> Result<(), DomainError> {
        self.change(|book| {
            if !book.methods.contains_key(&id) {
                return Err(DomainError::UnknownMethod);
            }
            book.ticket_settings.default_method = Some(id);
            Ok(())
        })
    }

    /// Sets what the ticket shop keeps of every ticket from the sheet.
    pub fn set_shop_fee(&mut self, fee: ShopFee) -> Result<(), DomainError> {
        self.change(|book| {
            if !book.ticket_settings.enabled {
                return Err(DomainError::TicketsOff);
            }
            book.ticket_settings.shop_fee = clean_shop_fee(fee)?;
            Ok(())
        })
    }

    /// Sets the planned tickets per order, in hundredths (planning only, R-BUD-5).
    pub fn set_planned_order_size(&mut self, size: u32) -> Result<(), DomainError> {
        self.change(|book| {
            if size < 100 {
                return Err(DomainError::NonPositiveAmount {
                    field: "plannedOrderSize".into(),
                });
            }
            book.ticket_settings.planned_order_size = size;
            Ok(())
        })
    }

    /// Plans the fees on ticket income (R-BUD-1): a budget line on the ticket fees category,
    /// made if needed, whose estimate is the expected fee on the ticket income lines. Refused
    /// while tickets are off or such a line exists.
    pub fn plan_ticket_fees(&mut self) -> Result<BudgetLineId, DomainError> {
        self.change(|book| {
            if !book.ticket_settings.enabled {
                return Err(DomainError::TicketsOff);
            }
            if book
                .budget_lines
                .values()
                .any(|b| b.draft.estimate == Estimate::TicketFees)
            {
                return Err(DomainError::TicketFeesEstimate);
            }
            let category = book.ticket_fees_account();
            let id = BudgetLineId(book.next.budget_line);
            book.next.budget_line += 1;
            book.budget_lines.insert(
                id,
                BudgetLine {
                    id,
                    draft: BudgetLineDraft {
                        category,
                        description: "Fees on ticket income".into(),
                        estimate: Estimate::TicketFees,
                        complete: false,
                        cost_centre: None,
                    },
                },
            );
            Ok(id)
        })
    }

    /// Whether an import has tickets paid with the method.
    fn imported_with(&self, id: MethodId) -> bool {
        self.imports
            .values()
            .flat_map(|i| &i.orders)
            .any(|o| o.method == id)
    }

    // --- imports -------------------------------------------------------------------------

    /// What importing `batch` dated `date` would change, compared with the import before that
    /// date (R-TKT-5). Dated before the latest import, it does not become the current sheet.
    pub fn preview_import(&self, batch: &TicketBatch, date: Date) -> ImportPreview {
        let imports = tickets::by_date(&self.imports);
        let previous = imports.iter().rev().find(|i| i.date <= date).copied();
        let current = imports.last().is_none_or(|i| i.date <= date);
        let mut preview = tickets::preview(
            batch,
            &self.tiers,
            &self.methods,
            self.ticket_settings.default_method,
            previous,
            current,
        );
        preview.order_ids_differ = differs(batch.order_ids(), tickets::order_ids(&self.imports));
        let mut after = self.clone();
        if after
            .import_tickets(batch, date, OffsetDateTime::UNIX_EPOCH)
            .is_ok()
        {
            preview.receipts_lost = self.receipts_lost_in(&after);
        }
        preview
    }

    /// The receipts that are in this book but not in `after`, by file name.
    fn receipts_lost_in(&self, after: &Book) -> Vec<String> {
        self.attachments
            .values()
            .filter(|a| !after.attachments.contains_key(&a.id))
            .map(|a| a.filename.clone())
            .collect()
    }

    /// Deletes an import, such as a wrongly chosen sheet: everything goes back to the sheets that
    /// are left (R-TKT-5). Refused while a cancellation still needs its tickets.
    pub fn delete_import(&mut self, id: ImportId) -> Result<TicketImport, DomainError> {
        self.change(|book| {
            let import = book.imports.remove(&id).ok_or(DomainError::UnknownImport)?;
            let needed = book
                .cancellations
                .values()
                .any(|c| check_cancellation(c, book).is_err());
            if needed {
                return Err(DomainError::ImportInUse);
            }
            Ok(import)
        })
    }

    /// What [`Book::delete_import`] would change.
    pub fn preview_delete_import(&self, id: ImportId) -> Result<ImportDeletion, DomainError> {
        let mut after = self.clone();
        after.delete_import(id)?;
        Ok(ImportDeletion {
            sold_before: self.tickets.total.sold,
            sold_after: after.tickets.total.sold,
            net_before: self.tickets.total.net,
            net_after: after.tickets.total.net,
            conflicts_before: self.tickets.conflict_count(),
            conflicts_after: after.tickets.conflict_count(),
            receipts_lost: self.receipts_lost_in(&after),
        })
    }

    /// Imports a batch of tickets as a snapshot dated `date`, the current one unless an import is
    /// dated later (R-TKT-5, R-TKT-8).
    /// Tier names and payment methods that match nothing block it (R-TKT-4), and so do orders
    /// paid in more than one way. The ticket income is regenerated from it (R-TKT-6).
    pub fn import_tickets(
        &mut self,
        batch: &TicketBatch,
        date: Date,
        at: OffsetDateTime,
    ) -> Result<ImportId, DomainError> {
        self.change(|book| {
            // A batch comes from a plugin, so nothing about its shape is taken for granted.
            let source = batch.source.trim();
            if source.is_empty() {
                return Err(DomainError::EmptyName {
                    field: "source".into(),
                });
            }
            // Every ticket has an order ID, or none does.
            let with_ids = batch.order_ids() == Some(true);
            let has_id = |t: &BatchTicket| t.order.as_ref().is_some_and(|o| !o.trim().is_empty());
            if batch.tickets.iter().any(|t| has_id(t) != with_ids) {
                return Err(DomainError::EmptyName {
                    field: "order".into(),
                });
            }
            if differs(batch.order_ids(), tickets::order_ids(&book.imports)) {
                return Err(DomainError::OrderIdsDiffer);
            }
            let orders = tickets::orders(
                batch,
                &book.tiers,
                &book.methods,
                book.ticket_settings.default_method,
            );
            if !orders.unknown.is_empty() {
                return Err(DomainError::UnknownTiers {
                    names: orders.unknown.into_iter().map(|u| u.name).collect(),
                });
            }
            if !orders.unknown_methods.is_empty() {
                return Err(DomainError::UnknownMethods {
                    names: orders.unknown_methods.into_iter().map(|u| u.name).collect(),
                });
            }
            if !orders.mixed.is_empty() {
                return Err(DomainError::MixedMethods {
                    orders: orders.mixed,
                });
            }
            let unpaid = orders.orders.iter().any(|o| {
                book.methods
                    .get(&o.method)
                    .is_none_or(|m| m.draft.account.is_none())
            });
            if unpaid {
                return Err(DomainError::NoTicketAccount);
            }
            let id = ImportId(book.next.import);
            book.next.import += 1;
            book.imports.insert(
                id,
                TicketImport {
                    id,
                    filename: source.to_owned(),
                    sha256: batch.sha256.clone(),
                    imported_at: at,
                    date,
                    orders: orders.orders,
                },
            );
            Ok(id)
        })
    }

    /// Changes the day an import stands for, e.g. for a file imported after the fact (R-TKT-8).
    /// This can change which import is current, and with it the income and the conflicts.
    pub fn set_import_date(&mut self, id: ImportId, date: Date) -> Result<(), DomainError> {
        self.change(|book| {
            let import = book
                .imports
                .get_mut(&id)
                .ok_or(DomainError::UnknownImport)?;
            import.date = date;
            Ok(())
        })
    }

    // --- manual sales --------------------------------------------------------------------

    /// Records tickets sold outside the sheet: income to the account or person who took the money
    /// (R-TKT-7).
    pub fn add_manual_sale(&mut self, draft: ManualSaleDraft) -> Result<ManualSaleId, DomainError> {
        self.change(|book| {
            let draft = clean_sale(draft, &book.tiers, &book.methods, &book.accounts)?;
            let id = ManualSaleId(book.next.manual_sale);
            book.next.manual_sale += 1;
            book.manual_sales.insert(id, ManualSale { id, draft });
            Ok(id)
        })
    }

    pub fn update_manual_sale(
        &mut self,
        id: ManualSaleId,
        draft: ManualSaleDraft,
    ) -> Result<(), DomainError> {
        self.change(|book| {
            let current = book
                .manual_sales
                .get(&id)
                .ok_or(DomainError::UnknownManualSale)?;
            let draft = clean_sale(draft, &book.tiers, &book.methods, &book.accounts)?;
            let cancelled: u32 = book
                .cancellations
                .values()
                .filter(|c| c.sale == Some(id))
                .map(|c| c.count)
                .sum();
            if cancelled > 0 && draft.tier != current.draft.tier {
                return Err(DomainError::SaleHasCancellations);
            }
            if draft.count < cancelled {
                return Err(DomainError::TooManyTickets);
            }
            book.manual_sales.insert(id, ManualSale { id, draft });
            Ok(())
        })
    }

    pub fn delete_manual_sale(&mut self, id: ManualSaleId) -> Result<ManualSale, DomainError> {
        self.change(|book| {
            if book.cancellations.values().any(|c| c.sale == Some(id)) {
                return Err(DomainError::SaleHasCancellations);
            }
            book.manual_sales
                .remove(&id)
                .ok_or(DomainError::UnknownManualSale)
        })
    }

    // --- cancellations -------------------------------------------------------------------

    /// Records a cancellation without a change in the sheet, on a sheet order or a manual sale
    /// (R-TKT-14). Its refund counts from now on; its tickets stay sold.
    pub fn add_cancellation(
        &mut self,
        draft: CancellationDraft,
    ) -> Result<CancellationId, DomainError> {
        self.change(|book| {
            let (tier, order, sale) = match draft.source {
                CancellationSource::Order { order, tier } => {
                    let order = order.trim().to_owned();
                    if most_ever(&book.imports, &order, tier) == 0 {
                        return Err(DomainError::UnknownOrder);
                    }
                    (tier, Some(order), None)
                }
                CancellationSource::Sale { sale } => {
                    let tier = book
                        .manual_sales
                        .get(&sale)
                        .ok_or(DomainError::UnknownManualSale)?
                        .draft
                        .tier;
                    (tier, None, Some(sale))
                }
            };
            let id = CancellationId(book.next.cancellation);
            book.next.cancellation += 1;
            let c = Cancellation {
                id,
                tier,
                count: draft.count,
                order,
                sale,
                gone: 0,
                note: clean(draft.note),
                terms: Some(draft.terms),
            };
            check_cancellation(&c, book)?;
            book.cancellations.insert(id, c);
            Ok(id)
        })
    }

    /// Changes the count, refund, date, payer or note of a cancellation.
    pub fn update_cancellation(
        &mut self,
        id: CancellationId,
        edit: CancellationEdit,
    ) -> Result<(), DomainError> {
        self.change(|book| {
            let current = book
                .cancellations
                .get(&id)
                .ok_or(DomainError::UnknownCancellation)?;
            if current.terms.is_none() {
                return Err(DomainError::CorrectionNotEditable);
            }
            let c = Cancellation {
                count: edit.count,
                note: clean(edit.note),
                terms: Some(edit.terms),
                ..current.clone()
            };
            check_cancellation(&c, book)?;
            book.cancellations.insert(id, c);
            Ok(())
        })
    }

    /// Deletes a cancellation or correction. Tickets it resolved are a conflict again.
    pub fn delete_cancellation(&mut self, id: CancellationId) -> Result<Cancellation, DomainError> {
        self.change(|book| {
            book.cancellations
                .remove(&id)
                .ok_or(DomainError::UnknownCancellation)
        })
    }

    /// Resolves tickets of a conflict, all of them or some (R-TKT-13).
    pub fn resolve_conflict(
        &mut self,
        order: &str,
        tier: TierId,
        resolution: Resolution,
    ) -> Result<CancellationId, DomainError> {
        self.change(|book| {
            let count = match &resolution {
                Resolution::Refund { count, .. }
                | Resolution::Match { count, .. }
                | Resolution::Correction { count, .. } => *count,
            };
            if count == 0 {
                return Err(DomainError::NonPositiveAmount {
                    field: "count".into(),
                });
            }
            let open = tickets::reckon(&tickets::by_date(&book.imports), &book.cancellations, None)
                .unresolved
                .get(&(order.to_owned(), tier))
                .map_or(0, |(count, _)| *count);
            if count > open {
                return Err(DomainError::TooManyTickets);
            }

            if let Resolution::Match { cancellation, .. } = resolution {
                let c = book
                    .cancellations
                    .get_mut(&cancellation)
                    .filter(|c| {
                        c.tier == tier && c.order.as_deref() == Some(order) && c.terms.is_some()
                    })
                    .ok_or(DomainError::UnknownCancellation)?;
                if c.gone + count > c.count {
                    return Err(DomainError::TooManyTickets);
                }
                c.gone += count;
                return Ok(cancellation);
            }

            let (terms, note) = match resolution {
                Resolution::Refund { terms, note, .. } => (Some(terms), note),
                Resolution::Correction { note, .. } => (None, note),
                Resolution::Match { .. } => unreachable!("handled above"),
            };
            let id = CancellationId(book.next.cancellation);
            book.next.cancellation += 1;
            let c = Cancellation {
                id,
                tier,
                count,
                order: Some(order.to_owned()),
                sale: None,
                gone: count,
                note: clean(note),
                terms,
            };
            check_cancellation(&c, book)?;
            book.cancellations.insert(id, c);
            Ok(id)
        })
    }

    // --- generated income ----------------------------------------------------------------

    /// Makes the ticket income match the tickets (R-TKT-6, R-TKT-7, R-TKT-15): one income per
    /// payment method of the latest import and its cancelled tickets, to the method's account,
    /// net of the fees; one per manual sale, to whoever took the money; and one negative income
    /// per refund, from whoever pays it. Existing ones keep their ids; ones no longer needed go.
    pub(super) fn sync_tickets(&mut self) -> Result<(), DomainError> {
        let existing: BTreeMap<Origin, TxnId> = self
            .txns
            .values()
            .filter(|t| t.origin.is_generated())
            .map(|t| (t.origin, t.id))
            .collect();
        if existing.is_empty() && self.imports.is_empty() && self.manual_sales.is_empty() {
            return Ok(());
        }
        let income = self.ticket_category(Role::Tickets, AccountKind::Income, TICKETS);
        let line = |account, amount| Line {
            account,
            amount,
            budget_line: None,
            cost_centre: None,
        };
        let pricing = Pricing {
            tiers: &self.tiers,
            methods: &self.methods,
            shop_fee: self.ticket_settings.shop_fee,
        };
        let by_date = tickets::by_date(&self.imports);
        let paid_with = methods_of(&by_date);
        // Fees go to a category made with the first fee, so it is found before anything is built.
        let current = tickets::figures_at(
            &pricing,
            &by_date,
            &self.manual_sales,
            &self.cancellations,
            None,
        )?;
        let any_fee = current.total.fees.is_positive();

        let mut wanted: BTreeMap<Origin, Wanted> = BTreeMap::new();
        if let Some(latest) = by_date.last() {
            let date = latest.date;
            let several = self.methods.len() > 1;
            for (method, money) in &current.per_method {
                if money.gross.is_zero() {
                    continue;
                }
                let m = self.methods.get(method).ok_or(DomainError::UnknownMethod)?;
                let account = m.draft.account.ok_or(DomainError::NoTicketAccount)?;
                let tiers: Vec<String> = money
                    .counts
                    .iter()
                    .filter(|(_, n)| **n > 0)
                    .filter_map(|(t, n)| Some(format!("{n} × {}", self.tiers.get(t)?.draft.name)))
                    .collect();
                let mut description = tiers.join(", ");
                if several {
                    description = format!("{description} · {}", m.draft.name);
                }
                let mut lines = vec![(Target::Income, -money.gross)];
                if money.fees.is_positive() {
                    lines.push((Target::Fees, money.fees));
                }
                lines.push((
                    Target::Account(account),
                    money.gross.checked_sub(money.fees)?,
                ));
                wanted.insert(
                    Origin::TicketImport { method: *method },
                    (date, description, None, lines),
                );
            }
        }
        for s in self.manual_sales.values() {
            let t = self
                .tiers
                .get(&s.draft.tier)
                .ok_or(DomainError::UnknownTier)?;
            let gross = t.gross(s.draft.count)?;
            if gross.is_zero() {
                continue;
            }
            let fees = sale_fees(s, &pricing)?;
            let mut lines = vec![(Target::Income, -gross)];
            if fees.is_positive() {
                lines.push((Target::Fees, fees));
            }
            lines.push((
                Target::Account(s.draft.destination),
                gross.checked_sub(fees)?,
            ));
            wanted.insert(
                Origin::TicketSale { sale: s.id },
                (
                    s.draft.date,
                    format!("{} × {}", s.draft.count, t.draft.name),
                    s.draft.reference.clone(),
                    lines,
                ),
            );
        }
        let fees_account = any_fee.then(|| self.ticket_fees_account());
        let mut wanted: BTreeMap<Origin, (Date, String, Option<String>, Vec<Line>)> = wanted
            .into_iter()
            .map(|(origin, (date, description, notes, targets))| {
                let lines = targets
                    .into_iter()
                    .filter(|(_, amount)| !amount.is_zero())
                    .map(|(target, amount)| {
                        let account = match target {
                            Target::Income => income,
                            Target::Fees => fees_account.unwrap_or(income),
                            Target::Account(a) => a,
                        };
                        line(account, amount)
                    })
                    .collect();
                (origin, (date, description, notes, lines))
            })
            .collect();
        let ticket_methods = self.methods.clone();

        let refunds: Vec<Cancellation> = self.cancellations.values().cloned().collect();
        for c in refunds {
            let Some(terms) = c.terms else { continue };
            let t = self.tiers.get(&c.tier).ok_or(DomainError::UnknownTier)?;
            let refund = t.refund(terms.refund_bp, c.count)?;
            if refund.is_zero() {
                continue;
            }
            let description = format!("Refund {} × {}", c.count, t.draft.name);
            let payer = terms
                .payer
                .or(default_payer(
                    &c,
                    &self.manual_sales,
                    &paid_with,
                    &ticket_methods,
                ))
                .ok_or(DomainError::NoTicketAccount)?;
            wanted.insert(
                Origin::TicketRefund { cancellation: c.id },
                (
                    terms.date,
                    description,
                    c.note,
                    vec![
                        line(self.ticket_refunds_account(), refund),
                        line(payer, -refund),
                    ],
                ),
            );
        }

        for (origin, id) in &existing {
            if !wanted.contains_key(origin) {
                self.remove_txn(*id);
            }
        }
        for (origin, (date, description, notes, lines)) in wanted {
            let id = match existing.get(&origin) {
                Some(id) => *id,
                None => {
                    let id = TxnId(self.next.txn);
                    self.next.txn += 1;
                    id
                }
            };
            self.txns.insert(
                id,
                Txn {
                    id,
                    kind: match origin {
                        Origin::TicketRefund { .. } => TxnKind::Refund,
                        _ => TxnKind::Income,
                    },
                    date,
                    description,
                    counterparty: None,
                    notes,
                    lines,
                    origin,
                    due: None,
                },
            );
        }
        Ok(())
    }

    /// The generated transactions by where they come from.
    pub(super) fn generated_txns(&self) -> BTreeMap<Origin, TxnId> {
        self.txns
            .values()
            .filter(|t| t.origin.is_generated())
            .map(|t| (t.origin, t.id))
            .collect()
    }

    fn ticket_fees_account(&mut self) -> AccountId {
        self.ticket_category(Role::TicketFees, AccountKind::Expense, TICKET_FEES)
    }

    fn ticket_refunds_account(&mut self) -> AccountId {
        self.ticket_category(Role::TicketRefunds, AccountKind::Income, TICKET_REFUNDS)
    }

    /// A generated category: the one with the role, else an unassigned one with the name, else
    /// a new one.
    pub(super) fn ticket_category(
        &mut self,
        role: Role,
        kind: AccountKind,
        name: &str,
    ) -> AccountId {
        if let Some(a) = self.account_by_role(role) {
            return a.id;
        }
        let named = self
            .account_by_name(kind, name)
            .filter(|a| a.role.is_none())
            .map(|a| a.id);
        match named.and_then(|id| self.accounts.get_mut(&id)) {
            Some(a) => {
                a.role = Some(role);
                a.id
            }
            None => self.insert_account(kind, name, Some(role)),
        }
    }
}

/// Where a line of generated income goes, before the fee category is looked up.
#[derive(Clone, Copy)]
enum Target {
    Income,
    Fees,
    Account(AccountId),
}

/// A generated transaction as it should be: date, description, notes and lines.
type Wanted = (Date, String, Option<String>, Vec<(Target, Cents)>);

/// Checks a cancellation against the rest of the book: a known tier and source, a refund of at
/// most 100 % from an asset or a person, a trimmed note, and no more tickets than there are.
fn check_cancellation(c: &Cancellation, book: &Book) -> Result<(), DomainError> {
    check_cancellation_parts(
        c,
        &book.tiers,
        &book.imports,
        &book.manual_sales,
        &book.cancellations,
        &book.accounts,
    )
}

fn check_cancellation_parts(
    c: &Cancellation,
    tiers: &BTreeMap<TierId, Tier>,
    imports: &BTreeMap<ImportId, TicketImport>,
    sales: &BTreeMap<ManualSaleId, ManualSale>,
    others: &BTreeMap<CancellationId, Cancellation>,
    accounts: &BTreeMap<AccountId, Account>,
) -> Result<(), DomainError> {
    if !tiers.contains_key(&c.tier) {
        return Err(DomainError::UnknownTier);
    }
    if c.count == 0 {
        return Err(DomainError::NonPositiveAmount {
            field: "count".into(),
        });
    }
    if let Some(RefundTerms {
        refund_bp, payer, ..
    }) = c.terms
    {
        if refund_bp > BP_FULL {
            return Err(DomainError::RefundTooHigh);
        }
        if let Some(payer) = payer {
            match accounts.get(&payer).map(|a| a.kind) {
                Some(AccountKind::Asset | AccountKind::Person) => {}
                None => {
                    return Err(DomainError::UnknownAccount {
                        field: "payer".into(),
                    });
                }
                Some(_) => {
                    return Err(DomainError::WrongAccountKind {
                        field: "payer".into(),
                    });
                }
            }
        }
    }
    let same_source = others
        .values()
        .filter(|o| o.id != c.id && o.sale == c.sale && o.order == c.order && o.tier == c.tier);
    let taken: u32 = same_source.map(|o| o.count).sum();
    let available = match (&c.order, c.sale) {
        (Some(order), None) => most_ever(imports, order, c.tier),
        (None, Some(sale)) => {
            let s = sales.get(&sale).ok_or(DomainError::UnknownManualSale)?;
            if s.draft.tier != c.tier {
                return Err(DomainError::UnknownManualSale);
            }
            s.draft.count
        }
        _ => return Err(DomainError::UnknownOrder),
    };
    if available == 0 {
        return Err(DomainError::UnknownOrder);
    }
    if taken + c.count > available || c.gone > c.count {
        return Err(DomainError::TooManyTickets);
    }
    Ok(())
}

/// A tier and a payment method that exist, a positive count, an asset or a person, and a
/// trimmed reference.
fn clean_sale(
    d: ManualSaleDraft,
    tiers: &BTreeMap<TierId, Tier>,
    methods: &BTreeMap<MethodId, PaymentMethod>,
    accounts: &BTreeMap<AccountId, Account>,
) -> Result<ManualSaleDraft, DomainError> {
    if !tiers.contains_key(&d.tier) {
        return Err(DomainError::UnknownTier);
    }
    if !methods.contains_key(&d.method) {
        return Err(DomainError::UnknownMethod);
    }
    if d.count == 0 {
        return Err(DomainError::NonPositiveAmount {
            field: "count".into(),
        });
    }
    match accounts.get(&d.destination).map(|a| a.kind) {
        Some(AccountKind::Asset | AccountKind::Person) => {}
        None => {
            return Err(DomainError::UnknownAccount {
                field: "destination".into(),
            });
        }
        Some(_) => {
            return Err(DomainError::WrongAccountKind {
                field: "destination".into(),
            });
        }
    }
    Ok(ManualSaleDraft {
        reference: clean(d.reference),
        ..d
    })
}

type TicketMaps = (
    BTreeMap<TierId, Tier>,
    BTreeMap<MethodId, PaymentMethod>,
    BTreeMap<ImportId, TicketImport>,
    BTreeMap<ManualSaleId, ManualSale>,
    BTreeMap<CancellationId, Cancellation>,
);

/// The ticket parts of a stored book.
pub(super) struct StoredTickets {
    pub tiers: Vec<Tier>,
    pub methods: Vec<PaymentMethod>,
    pub imports: Vec<TicketImport>,
    pub sales: Vec<ManualSale>,
    pub cancellations: Vec<Cancellation>,
}

/// Checks stored tiers, payment methods, imports, manual sales and cancellations, with the ticket
/// settings, the way the commands would have made them.
pub(super) fn check_parts(
    stored: StoredTickets,
    settings: &TicketSettings,
    next: &NextIds,
    accounts: &BTreeMap<AccountId, Account>,
) -> Result<TicketMaps, DomainError> {
    let bad = |reason: &str| DomainError::Inconsistent {
        reason: reason.to_owned(),
    };

    let mut tier_map = BTreeMap::new();
    for t in stored.tiers {
        if t.id.0 >= next.tier
            || clean_tier(t.draft.clone(), Some(t.id), &tier_map).as_ref() != Ok(&t.draft)
        {
            return Err(bad("ticket tier with an invalid name, price or alias"));
        }
        tier_map.insert(t.id, t);
    }

    let mut method_map = BTreeMap::new();
    for m in stored.methods {
        if m.id.0 >= next.method
            || clean_method(m.draft.clone(), Some(m.id), &method_map, accounts).as_ref()
                != Ok(&m.draft)
        {
            return Err(bad(
                "payment method with an invalid name, fee, account or alias",
            ));
        }
        method_map.insert(m.id, m);
    }
    let default_ok = match settings.default_method {
        Some(id) => settings.enabled && method_map.contains_key(&id),
        None => !settings.enabled && method_map.is_empty(),
    };
    if !default_ok
        || (!settings.enabled && !tier_map.is_empty())
        || clean_shop_fee(settings.shop_fee) != Ok(settings.shop_fee)
        || settings.planned_order_size < 100
    {
        return Err(bad("ticket settings do not fit the tickets"));
    }

    let mut import_map = BTreeMap::new();
    for i in stored.imports {
        let sorted = i
            .orders
            .windows(2)
            .all(|w| (&w[0].order, w[0].tier) < (&w[1].order, w[1].tier));
        let valid = i.orders.iter().all(|o| {
            o.count > 0
                && tier_map.contains_key(&o.tier)
                && method_map
                    .get(&o.method)
                    .is_some_and(|m| m.draft.account.is_some())
        });
        // With order IDs, an order is paid one way.
        let one_way = i.orders.windows(2).all(|w| {
            w[0].order != w[1].order
                || w[0].order == tickets::NO_ORDER
                || w[0].method == w[1].method
        });
        if i.id.0 >= next.import || !sorted || !valid || !one_way {
            return Err(bad(
                "ticket import with unknown tiers or methods, or repeated orders",
            ));
        }
        import_map.insert(i.id, i);
    }

    let mut sale_map = BTreeMap::new();
    for s in stored.sales {
        if s.id.0 >= next.manual_sale
            || clean_sale(s.draft.clone(), &tier_map, &method_map, accounts).as_ref()
                != Ok(&s.draft)
        {
            return Err(bad("manual sale with an unknown tier or destination"));
        }
        sale_map.insert(s.id, s);
    }

    let mut cancellation_map = BTreeMap::new();
    for c in stored.cancellations {
        let correction_ok = c.terms.is_some() || (c.order.is_some() && c.gone == c.count);
        if c.id.0 >= next.cancellation
            || !correction_ok
            || c.note != clean(c.note.clone())
            || check_cancellation_parts(
                &c,
                &tier_map,
                &import_map,
                &sale_map,
                &cancellation_map,
                accounts,
            )
            .is_err()
        {
            return Err(bad("ticket cancellation that does not fit its tickets"));
        }
        cancellation_map.insert(c.id, c);
    }
    Ok((tier_map, method_map, import_map, sale_map, cancellation_map))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AccountDraft, AssetType, EventDetails};

    #[test]
    fn a_fee_category_with_the_name_is_reused() {
        let details = EventDetails {
            currency: Default::default(),
            name: "E".into(),
            starts_on: None,
            ends_on: None,
            location: None,
            notes: None,
        };
        let accounts = [AccountDraft {
            name: "Bank".into(),
            asset_type: AssetType::Bank,
        }];
        let mut book = Book::new(details, &accounts).unwrap();
        let own = book
            .add_account(AccountKind::Expense, "ticket fees")
            .unwrap();
        assert_eq!(book.ticket_fees_account(), own);
        assert_eq!(book.account(own).unwrap().role, Some(Role::TicketFees));
        assert_eq!(book.ticket_fees_account(), own);
    }
}
