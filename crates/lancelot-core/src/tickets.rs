//! Ticket sales (requirements §5.6): tiers, imports of the ticket sheet and manual sales, and
//! what they add up to.
//!
//! The sheet is the source of truth for ticket income (R-TKT-11). Each import is kept as a
//! snapshot of its orders, which gives the sales over time ([`crate::sales`]), and tickets that
//! left the sheet become conflicts (R-TKT-12). Imports count in the order of their dates, so a
//! file imported after the fact takes its place in the past. Conflicts are derived from the imports; only
//! their resolutions are stored, as [`Cancellation`]s. The income and the refunds are generated
//! by [`crate::Book`] (R-TKT-6, R-TKT-7, R-TKT-15).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime};
use ts_rs::TS;

use crate::error::DomainError;
use crate::model::{
    AccountId, CancellationId, ImportId, ManualSaleId, MethodId, OpenItem, Origin, TierId, TxnId,
};
use crate::money::{Cents, MoneyError, percent_bp, try_sum};
use crate::payments::{
    FeeMix, FeeRate, Payment, PaymentMethod, ShopFee, Sold, expected_rate, fee_mix, payment_fees,
};
use crate::sales::{SalesPoint, sales_over_time};

/// Every ticket sold at one moment, from wherever it was read: what a ticket source hands in to
/// be imported (R-TKT-3). The core doesn't know where it came from. Only the order, the tier and
/// how it was paid are here, so personal data can't reach the event (R-TKT-17).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TicketBatch {
    /// What the tickets were read from, as shown in the list of imports, e.g. a file name.
    pub source: String,
    /// SHA-256 of what was read, lower-case hex (R-TKT-5). The same hash means the same content.
    pub sha256: String,
    pub tickets: Vec<BatchTicket>,
}

/// One ticket.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BatchTicket {
    pub tier: String,
    /// The order it belongs to. A source without order IDs leaves it out on every ticket, and
    /// an event's imports either all have them or none do.
    #[serde(default)]
    pub order: Option<String>,
    /// How it was paid, as the source writes it. Left out or empty, the event's default payment
    /// method.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub method: Option<String>,
}

/// The order every ticket of a source without order IDs is kept under: one per tier, with no
/// name. A real order ID is never empty, so they can't be mixed up.
pub const NO_ORDER: &str = "";

impl TicketBatch {
    /// Whether its tickets have order IDs. `None` without tickets, which fits any event.
    pub fn order_ids(&self) -> Option<bool> {
        self.tickets.first().map(|t| t.order.is_some())
    }
}

/// Whether the event sells tickets at all, and how they are paid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS, Deserialize)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct TicketSettings {
    pub enabled: bool,
    /// The payment method of tickets the source gives none for. Set exactly while tickets are on.
    pub default_method: Option<MethodId>,
    /// What the ticket shop keeps of every ticket from the sheet.
    pub shop_fee: ShopFee,
    /// Planned tickets per order, in hundredths: `150` is 1,5. Planning only (R-BUD-5).
    pub planned_order_size: u32,
}

/// A kind of ticket with its price (R-TKT-1). Its fees depend on how it is paid.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS, Deserialize)]
#[ts(export)]
pub struct Tier {
    pub id: TierId,
    #[serde(flatten)]
    pub draft: TierDraft,
}

/// What the tier form fills in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS, Deserialize)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct TierDraft {
    pub name: String,
    /// The gross price of one ticket.
    pub price: Cents,
    pub quota: Option<u32>,
    /// Other names the sheet uses for this tier (R-TKT-2). The tier's own name always matches.
    pub aliases: Vec<String>,
}

/// A percentage of `count` tickets and what remains of their price: a fee or a refund.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct TicketShare {
    pub part: Cents,
    pub rest: Cents,
}

/// The one rule for a refund (R-COR-6): rounded half-up to the cent on each ticket (R-TKT-15).
/// The forms preview it through a command.
pub fn ticket_share(price: Cents, bp: u32, count: u32) -> Result<TicketShare, MoneyError> {
    let count = i64::from(count);
    let part = percent_bp(price, bp)?.checked_mul(count)?;
    Ok(TicketShare {
        part,
        rest: price.checked_mul(count)?.checked_sub(part)?,
    })
}

impl Tier {
    /// What `count` tickets cost, before fees and refunds.
    pub fn gross(&self, count: u32) -> Result<Cents, MoneyError> {
        self.draft.price.checked_mul(i64::from(count))
    }

    /// The refund on `count` tickets.
    pub fn refund(&self, refund_bp: u32, count: u32) -> Result<Cents, MoneyError> {
        Ok(ticket_share(self.draft.price, refund_bp, count)?.part)
    }

    /// Whether `name` from the sheet means this tier: its name or one of its aliases,
    /// ignoring case and surrounding spaces.
    pub fn matches(&self, name: &str) -> bool {
        std::iter::once(&self.draft.name)
            .chain(&self.draft.aliases)
            .any(|n| same_name(n, name))
    }
}

pub(crate) fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// One import of the ticket sheet (R-TKT-5). The file itself is not stored (R-TKT-17).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct TicketImport {
    pub id: ImportId,
    pub filename: String,
    /// SHA-256 of the file, lower-case hex.
    pub sha256: String,
    #[serde(with = "time::serde::rfc3339")]
    #[ts(type = "string")]
    pub imported_at: OffsetDateTime,
    /// The day the counts stand for, the import day unless changed (R-TKT-8).
    #[ts(type = "string")]
    pub date: Date,
    /// Tickets per order and tier with how they were paid, sorted by order and tier. Order IDs are the only buyer data kept (R-TKT-18);
    /// they stay out of the change log, and the snapshot only has those of conflicts and
    /// cancellations.
    #[serde(skip)]
    #[ts(skip)]
    pub orders: Vec<OrderCount>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct OrderCount {
    pub order: String,
    pub tier: TierId,
    /// With order IDs, every tier of an order has the same method.
    pub method: MethodId,
    pub count: u32,
}

impl TicketImport {
    /// Whether its tickets have order IDs. `None` without tickets.
    pub fn order_ids(&self) -> Option<bool> {
        self.orders.first().map(|o| o.order != NO_ORDER)
    }

    /// Tickets per payment method.
    pub fn method_counts(&self) -> BTreeMap<MethodId, u32> {
        let mut out = BTreeMap::new();
        for o in &self.orders {
            *out.entry(o.method).or_insert(0) += o.count;
        }
        out
    }

    /// Tickets per tier.
    pub fn counts(&self) -> BTreeMap<TierId, u32> {
        let mut out = BTreeMap::new();
        for o in &self.orders {
            *out.entry(o.tier).or_insert(0) += o.count;
        }
        out
    }
}

/// Tickets sold outside the sheet, e.g. at the door (R-TKT-7).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS, Deserialize)]
#[ts(export)]
pub struct ManualSale {
    pub id: ManualSaleId,
    #[serde(flatten)]
    pub draft: ManualSaleDraft,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS, Deserialize)]
#[ts(export)]
pub struct ManualSaleDraft {
    pub tier: TierId,
    pub count: u32,
    /// How it was paid: its fee. The money still goes to `destination`.
    pub method: MethodId,
    /// The account or person who received the money.
    pub destination: AccountId,
    #[ts(type = "string")]
    pub date: Date,
    pub reference: Option<String>,
}

/// A cancelled ticket, or a correction of the sheet (R-TKT-13, R-TKT-14).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct Cancellation {
    pub id: CancellationId,
    pub tier: TierId,
    pub count: u32,
    /// The sheet order it belongs to, unless it belongs to a manual sale. Order IDs stay out of
    /// the change log (R-TKT-18); the view carries them to the screen.
    #[serde(skip)]
    #[ts(skip)]
    pub order: Option<String>,
    pub sale: Option<ManualSaleId>,
    /// How many of its tickets were confirmed as gone from the sheet. The rest are still in it,
    /// like a partial refund on an order that stays (R-TKT-14).
    pub gone: u32,
    pub note: Option<String>,
    /// `None` for a correction: the ticket was never really sold.
    pub terms: Option<RefundTerms>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS, Deserialize)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct RefundTerms {
    /// In basis points: `10000` is the whole price back, `0` keeps it all.
    pub refund_bp: u32,
    #[ts(type = "string")]
    pub date: Date,
    /// Who pays. `None`: whoever received the money, the account of the order's payment method
    /// for the sheet and the destination of a manual sale (R-TKT-15).
    pub payer: Option<AccountId>,
}

/// A cancellation recorded without a change in the sheet (R-TKT-14).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS, Deserialize)]
#[ts(export)]
pub struct CancellationDraft {
    pub source: CancellationSource,
    pub count: u32,
    pub terms: RefundTerms,
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS, Deserialize)]
#[ts(export)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum CancellationSource {
    Order { order: String, tier: TierId },
    Sale { sale: ManualSaleId },
}

/// What can change on a recorded cancellation: its tickets stay where they are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS, Deserialize)]
#[ts(export)]
pub struct CancellationEdit {
    pub count: u32,
    pub terms: RefundTerms,
    pub note: Option<String>,
}

/// How a conflict is resolved, wholly or in part (R-TKT-13).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS, Deserialize)]
#[ts(export)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum Resolution {
    /// A cancellation with a refund of 0–100 %.
    Refund {
        count: u32,
        terms: RefundTerms,
        note: Option<String>,
    },
    /// The tickets of a cancellation recorded earlier (R-TKT-14).
    Match {
        cancellation: CancellationId,
        count: u32,
    },
    /// The tickets were never really sold: no income and no refund.
    Correction { count: u32, note: Option<String> },
}

/// Tickets per (order ID, tier) from a batch, with what does not fit.
pub(crate) struct Orders {
    pub orders: Vec<OrderCount>,
    /// Unknown tier names as first spelled in the batch, with their number of tickets.
    pub unknown: Vec<UnknownTier>,
    /// Unknown payment methods, the same way.
    pub unknown_methods: Vec<UnknownTier>,
    /// Orders whose tickets were paid in more than one way. Without order IDs: the tiers'
    /// sheet orders ([`NO_ORDER`]), whose tickets must all be paid the same way.
    pub mixed: Vec<String>,
    /// Tickets with no payment method, which get the default.
    pub defaulted: u32,
}

fn count_unknown(unknown: &mut Vec<UnknownTier>, name: &str) {
    match unknown.iter_mut().find(|u| same_name(&u.name, name)) {
        Some(u) => u.rows += 1,
        None => unknown.push(UnknownTier {
            name: name.to_owned(),
            rows: 1,
        }),
    }
}

pub(crate) fn orders(
    batch: &TicketBatch,
    tiers: &BTreeMap<TierId, Tier>,
    methods: &BTreeMap<MethodId, PaymentMethod>,
    default_method: Option<MethodId>,
) -> Orders {
    let mut counts: BTreeMap<(String, TierId), (BTreeSet<MethodId>, u32)> = BTreeMap::new();
    let mut unknown = Vec::new();
    let mut unknown_methods = Vec::new();
    let mut defaulted = 0;
    for row in &batch.tickets {
        let named = row
            .method
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty());
        let method = match named {
            Some(name) => match methods.values().find(|m| m.matches(name)) {
                Some(m) => Some(m.id),
                None => {
                    count_unknown(&mut unknown_methods, name);
                    None
                }
            },
            None => {
                defaulted += 1;
                default_method
            }
        };
        let Some(t) = tiers.values().find(|t| t.matches(&row.tier)) else {
            count_unknown(&mut unknown, &row.tier);
            continue;
        };
        let Some(method) = method else { continue };
        let order = row.order.clone().unwrap_or_else(|| NO_ORDER.to_owned());
        let entry = counts.entry((order, t.id)).or_default();
        entry.0.insert(method);
        entry.1 += 1;
    }
    let mut by_order: BTreeMap<&str, BTreeSet<MethodId>> = BTreeMap::new();
    for ((order, _), (methods, _)) in &counts {
        // Without order IDs each tier is an order of its own, so only a tier can mix methods.
        if order != NO_ORDER || methods.len() > 1 {
            by_order.entry(order).or_default().extend(methods);
        }
    }
    let mixed = by_order
        .into_iter()
        .filter(|(_, m)| m.len() > 1)
        .map(|(order, _)| order.to_owned())
        .collect();
    Orders {
        orders: counts
            .into_iter()
            .map(|((order, tier), (methods, count))| OrderCount {
                order,
                tier,
                method: methods.first().copied().unwrap_or(MethodId(0)),
                count,
            })
            .collect(),
        unknown,
        unknown_methods,
        mixed,
        defaulted,
    }
}

/// What an import would change, shown before it is confirmed (R-TKT-4, R-TKT-5).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    pub filename: String,
    pub sha256: String,
    /// The same file as the import the changes are counted from.
    pub same_file: bool,
    /// The import the changes are counted from: the latest one up to the snapshot date.
    pub previous: Option<ImportId>,
    /// Whether it becomes the sheet the income comes from. If an import is dated later, that one
    /// stays current and this one only adds to the sales over time.
    pub current: bool,
    /// Tickets in the sheet that belong to a known tier.
    pub tickets: u32,
    /// Tier names that match no tier or alias. They block the import until mapped.
    pub unknown: Vec<UnknownTier>,
    /// Payment methods that match no method or alias. They block the import until mapped.
    pub unknown_methods: Vec<UnknownTier>,
    /// Orders with tickets paid in more than one way; without order IDs, [`NO_ORDER`] for a tier
    /// paid in more than one way. They block the import.
    pub mixed_methods: Vec<String>,
    /// Tickets per payment method, in method order.
    pub methods: Vec<MethodCount>,
    /// Tickets without a payment method, counted with the default one.
    pub defaulted: u32,
    /// The event's other imports have order IDs and this one has none, or the other way round.
    /// It blocks the import.
    pub order_ids_differ: bool,
    /// Every tier that has tickets before or after, in tier order.
    pub tiers: Vec<TierChange>,
    /// Orders with fewer tickets of a tier than before (R-TKT-12).
    pub removed: Vec<OrderChange>,
    /// Receipts on generated income that would go with it, by file name.
    pub receipts_lost: Vec<String>,
}

/// What deleting an import would change. It goes back to the sheets that are left.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ImportDeletion {
    pub sold_before: u32,
    pub sold_after: u32,
    pub net_before: Cents,
    pub net_after: Cents,
    pub conflicts_before: u32,
    pub conflicts_after: u32,
    /// Receipts on generated income that would go with it, by file name.
    pub receipts_lost: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct MethodCount {
    pub method: MethodId,
    pub count: u32,
}

/// A name in the sheet that matches nothing, a tier or a payment method, with its tickets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct UnknownTier {
    pub name: String,
    pub rows: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct TierChange {
    pub tier: TierId,
    pub before: u32,
    pub after: u32,
    /// New tickets, counted per order: a tier can gain and lose tickets in one import.
    pub added: u32,
    pub removed: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct OrderChange {
    pub order: String,
    pub tier: TierId,
    pub before: u32,
    pub after: u32,
}

pub(crate) fn preview(
    batch: &TicketBatch,
    tiers: &BTreeMap<TierId, Tier>,
    methods: &BTreeMap<MethodId, PaymentMethod>,
    default_method: Option<MethodId>,
    previous: Option<&TicketImport>,
    current: bool,
) -> ImportPreview {
    let Orders {
        orders,
        unknown,
        unknown_methods,
        mixed,
        defaulted,
    } = orders(batch, tiers, methods, default_method);
    let mut per_method: BTreeMap<MethodId, u32> = BTreeMap::new();
    for o in &orders {
        *per_method.entry(o.method).or_insert(0) += o.count;
    }
    let key = |o: &OrderCount| (o.order.clone(), o.tier);
    let before: BTreeMap<_, u32> = previous
        .map(|p| p.orders.iter().map(|o| (key(o), o.count)).collect())
        .unwrap_or_default();
    let after: BTreeMap<_, u32> = orders.iter().map(|o| (key(o), o.count)).collect();

    let mut changes: BTreeMap<TierId, TierChange> = BTreeMap::new();
    let mut removed = Vec::new();
    let keys: std::collections::BTreeSet<_> = before.keys().chain(after.keys()).collect();
    for k in keys {
        let (b, a) = (
            before.get(k).copied().unwrap_or(0),
            after.get(k).copied().unwrap_or(0),
        );
        let (order, tier) = k;
        let c = changes.entry(*tier).or_insert(TierChange {
            tier: *tier,
            before: 0,
            after: 0,
            added: 0,
            removed: 0,
        });
        c.before += b;
        c.after += a;
        c.added += a.saturating_sub(b);
        c.removed += b.saturating_sub(a);
        if a < b {
            removed.push(OrderChange {
                order: order.clone(),
                tier: *tier,
                before: b,
                after: a,
            });
        }
    }
    ImportPreview {
        filename: batch.source.clone(),
        sha256: batch.sha256.clone(),
        same_file: previous.is_some_and(|p| p.sha256 == batch.sha256),
        previous: previous.map(|p| p.id),
        current,
        tickets: orders.iter().map(|o| o.count).sum(),
        unknown,
        unknown_methods,
        mixed_methods: mixed,
        methods: per_method
            .into_iter()
            .map(|(method, count)| MethodCount { method, count })
            .collect(),
        defaulted,
        order_ids_differ: false,
        tiers: changes.into_values().collect(),
        removed,
        receipts_lost: Vec::new(),
    }
}

/// Checks a tier against the others: a name, a price, a positive quota,
/// and names and aliases that no other tier uses. Aliases are trimmed and deduplicated.
pub(crate) fn clean_tier(
    d: TierDraft,
    id: Option<TierId>,
    tiers: &BTreeMap<TierId, Tier>,
) -> Result<TierDraft, DomainError> {
    let name = d.name.trim().to_owned();
    if name.is_empty() {
        return Err(DomainError::EmptyName {
            field: "name".into(),
        });
    }
    if d.price.is_negative() {
        return Err(DomainError::NegativeAmount {
            field: "price".into(),
        });
    }
    if d.quota == Some(0) {
        return Err(DomainError::NonPositiveAmount {
            field: "quota".into(),
        });
    }
    let mut aliases: Vec<String> = Vec::new();
    for (i, alias) in d.aliases.iter().enumerate() {
        let alias = alias.trim();
        if alias.is_empty() {
            return Err(DomainError::EmptyName {
                field: format!("aliases[{i}]"),
            });
        }
        if !same_name(alias, &name) && !aliases.iter().any(|a| same_name(a, alias)) {
            aliases.push(alias.to_owned());
        }
    }
    let draft = TierDraft { name, aliases, ..d };
    for other in tiers.values().filter(|t| Some(t.id) != id) {
        if other.matches(&draft.name) {
            return Err(DomainError::DuplicateName {
                field: "name".into(),
            });
        }
        if let Some(i) = d.aliases.iter().position(|a| other.matches(a)) {
            return Err(DomainError::DuplicateName {
                field: format!("aliases[{i}]"),
            });
        }
        if draft
            .aliases
            .iter()
            .any(|a| same_name(a, &other.draft.name))
        {
            return Err(DomainError::DuplicateName {
                field: "aliases".into(),
            });
        }
    }
    Ok(draft)
}

/// Whether an event's imports have order IDs, `None` until one has tickets.
pub(crate) fn order_ids(imports: &BTreeMap<ImportId, TicketImport>) -> Option<bool> {
    imports.values().find_map(TicketImport::order_ids)
}

/// The imports in the order they count in: by date, then by id. The last one is the current one.
pub(crate) fn by_date(imports: &BTreeMap<ImportId, TicketImport>) -> Vec<&TicketImport> {
    let mut ordered: Vec<&TicketImport> = imports.values().collect();
    ordered.sort_by_key(|i| (i.date, i.id));
    ordered
}

/// Tickets that left the sheet, per order and tier, set against their resolutions.
pub(crate) struct Reckoning {
    /// Unresolved tickets per order and tier, and the import that last removed some.
    pub unresolved: BTreeMap<(String, TierId), (u32, ImportId)>,
    /// How many tickets of each cancellation really are gone from the sheet now. It is less than
    /// the stored `gone` once tickets return, which then count as in the sheet again.
    pub gone: BTreeMap<CancellationId, u32>,
    /// Cancelled tickets no longer in the sheet per tier: still sold (R-TKT-15).
    pub cancelled: BTreeMap<TierId, u32>,
    /// The same per order and tier, for their fees.
    pub cancelled_orders: BTreeMap<(String, TierId), u32>,
    /// Sold tickets per tier whose place is free again: every cancelled one, whether it left the
    /// sheet or not and whatever the refund. Corrections were never sold.
    pub freed: BTreeMap<TierId, u32>,
}

/// An order's tickets of a tier are missing when it has fewer than it ever had, so tickets that
/// come back fill the gap first and a growing tier hides nothing (R-TKT-12). `imports` come in
/// the order of [`by_date`]. With `until`, a place is free only from its cancellation's date on.
pub(crate) fn reckon(
    imports: &[&TicketImport],
    cancellations: &BTreeMap<CancellationId, Cancellation>,
    until: Option<Date>,
) -> Reckoning {
    // (most ever, now, the import that last lowered it)
    let mut seen: BTreeMap<(&str, TierId), (u32, u32, ImportId)> = BTreeMap::new();
    for import in imports {
        let now: BTreeMap<(&str, TierId), u32> = import
            .orders
            .iter()
            .map(|o| ((o.order.as_str(), o.tier), o.count))
            .collect();
        for (key, s) in &mut seen {
            let count = now.get(key).copied().unwrap_or(0);
            if count < s.1 {
                s.2 = import.id;
            }
            s.1 = count;
        }
        for (key, count) in now {
            let s = seen.entry(key).or_insert((0, 0, import.id));
            s.0 = s.0.max(count);
            s.1 = count;
        }
    }

    let mut left: BTreeMap<(&str, TierId), u32> = seen
        .iter()
        .map(|(key, s)| (*key, s.0 - s.1))
        .filter(|(_, missing)| *missing > 0)
        .collect();
    let mut in_sheet: BTreeMap<(&str, TierId), u32> =
        seen.iter().map(|(key, s)| (*key, s.1)).collect();
    let mut gone = BTreeMap::new();
    let mut cancelled: BTreeMap<TierId, u32> = BTreeMap::new();
    let mut cancelled_orders: BTreeMap<(String, TierId), u32> = BTreeMap::new();
    let mut freed: BTreeMap<TierId, u32> = BTreeMap::new();
    for c in cancellations.values() {
        let mut count = 0;
        if let Some(order) = &c.order
            && let Some(missing) = left.get_mut(&(order.as_str(), c.tier))
        {
            count = c.gone.min(*missing);
            *missing -= count;
        }
        gone.insert(c.id, count);
        if c.terms.is_some() && count > 0 {
            *cancelled.entry(c.tier).or_insert(0) += count;
            if let Some(order) = &c.order {
                *cancelled_orders.entry((order.clone(), c.tier)).or_insert(0) += count;
            }
        }
        if c.terms.is_some_and(|t| until.is_none_or(|d| t.date <= d)) {
            // Tickets it holds in the sheet, unless the order no longer has them. On a manual
            // sale, all of them.
            let staying = match &c.order {
                Some(order) => in_sheet
                    .get_mut(&(order.as_str(), c.tier))
                    .map_or(0, |held| {
                        let staying = (c.count - count).min(*held);
                        *held -= staying;
                        staying
                    }),
                None => c.count,
            };
            *freed.entry(c.tier).or_insert(0) += count + staying;
        }
    }
    let unresolved = left
        .into_iter()
        .filter(|(_, count)| *count > 0)
        .map(|((order, tier), count)| {
            let since = seen[&(order, tier)].2;
            ((order.to_owned(), tier), (count, since))
        })
        .collect();
    Reckoning {
        unresolved,
        gone,
        cancelled,
        cancelled_orders,
        freed,
    }
}

/// The most tickets of a tier an order ever had. Zero when the sheet never had them.
pub(crate) fn most_ever(
    imports: &BTreeMap<ImportId, TicketImport>,
    order: &str,
    tier: TierId,
) -> u32 {
    imports
        .values()
        .flat_map(|i| &i.orders)
        .filter(|o| o.tier == tier && o.order == order)
        .map(|o| o.count)
        .max()
        .unwrap_or(0)
}

/// An order with tickets that left the sheet and have no resolution yet (R-TKT-13).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct OrderConflict {
    pub order: String,
    /// In tier order.
    pub removed: Vec<RemovedTickets>,
    /// Tickets of other tiers this order gained meanwhile: together with a removal, a changed
    /// tier, normally resolved as a correction (R-TKT-12).
    pub added: Vec<TierCount>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct RemovedTickets {
    pub tier: TierId,
    /// Still to resolve.
    pub count: u32,
    /// The import that last removed some.
    pub since: ImportId,
    /// Cancellations recorded earlier for this order and tier (R-TKT-14).
    pub matches: Vec<ConflictMatch>,
    /// Who pays a refund unless another payer is chosen: the account of the payment method the
    /// order was last paid with.
    pub payer: Option<AccountId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ConflictMatch {
    pub cancellation: CancellationId,
    /// How many of the removed tickets it covers.
    pub count: u32,
    pub refund_bp: u32,
}

/// A cancellation with what it comes to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct CancellationView {
    #[serde(flatten)]
    pub cancellation: Cancellation,
    pub order: Option<String>,
    /// Its tickets that really are gone from the sheet now.
    pub gone_now: u32,
    /// Refund per ticket, rounded half-up to the cent (R-TKT-15).
    pub per_ticket: Cents,
    /// Count × per ticket.
    pub refund: Cents,
    /// Who pays, also when nobody was chosen. Absent for a correction.
    pub payer: Option<AccountId>,
    /// The generated refund, absent when there is nothing to pay.
    pub txn: Option<TxnId>,
}

/// Every ticket figure the UI shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Tickets {
    /// In creation order.
    pub tiers: Vec<TierFigures>,
    pub total: TicketTotals,
    /// Oldest first; the last one is the current one.
    pub imports: Vec<ImportSummary>,
    /// By date, then by id.
    pub manual_sales: Vec<ManualSaleView>,
    /// By order ID. Without order IDs there is one, for the order with no name ([`NO_ORDER`]).
    pub conflicts: Vec<OrderConflict>,
    /// Whether the imports have order IDs. `None` until an import has tickets: then either
    /// kind can be imported.
    pub order_ids: Option<bool>,
    /// Oldest first.
    pub cancellations: Vec<CancellationView>,
    /// Sales over time, oldest first (R-TKT-8).
    pub sales: Vec<SalesPoint>,
    /// The payment methods with what was paid with them, in creation order.
    pub methods: Vec<MethodFigures>,
    /// What one more ticket is expected to cost in fees, from [`Tickets::fee_mix`] (R-TKT-9).
    pub expected_fee: FeeRate,
    /// The payment methods' shares and the tickets per order the expected fee is worked out from.
    pub fee_mix: FeeMix,
    /// How each order's tickets of a tier were paid, as the latest import that had them says:
    /// a cancellation's refund comes from that method's account. By order, then tier.
    pub paid_with: Vec<OrderMethod>,
}

/// The payment method an order's tickets of one tier were paid with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct OrderMethod {
    pub order: String,
    pub tier: TierId,
    pub method: MethodId,
}

/// A payment method and its tickets: from the latest sheet with its cancelled tickets, and
/// manual sales.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct MethodFigures {
    #[serde(flatten)]
    pub method: PaymentMethod,
    pub tickets: u32,
    pub gross: Cents,
    pub fees: Cents,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct TierFigures {
    #[serde(flatten)]
    pub tier: Tier,
    #[serde(flatten)]
    pub figures: TicketTotals,
}

/// Tickets and money of one tier or of all of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct TicketTotals {
    /// In the latest import.
    pub sheet: u32,
    /// Cancelled and no longer in the sheet. Still sold; refunds are apart (R-TKT-15).
    pub cancelled: u32,
    /// Sold manually.
    pub manual: u32,
    /// All three together.
    pub sold: u32,
    /// Places taken against the quota: sold minus every cancelled ticket, also the ones still
    /// in the sheet or on a manual sale.
    pub places: u32,
    /// Removed from the sheet without a resolution: not sold for now (R-TKT-16).
    pub unresolved: u32,
    /// Sold × price.
    pub gross: Cents,
    /// The payment and shop fees on the tier's tickets, a fixed fee per order shared out over its
    /// tiers by their gross. They are not refunded (R-TKT-15).
    pub fees: Cents,
    /// All refunds of the tier.
    pub refunds: Cents,
    /// Gross minus fees and refunds.
    pub net: Cents,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ImportSummary {
    #[serde(flatten)]
    pub import: TicketImport,
    pub tickets: u32,
    /// Tickets per tier, in tier order; tiers without tickets are left out.
    pub counts: Vec<TierCount>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct TierCount {
    pub tier: TierId,
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ManualSaleView {
    #[serde(flatten)]
    pub sale: ManualSale,
    pub gross: Cents,
    /// Its payment method's fee.
    pub fees: Cents,
    /// The generated income, absent for free tickets.
    pub txn: Option<TxnId>,
}

impl Tickets {
    /// Conflicts per order and tier: what the navigation badge and the open item count.
    pub fn conflict_count(&self) -> u32 {
        self.conflicts.iter().map(|c| c.removed.len() as u32).sum()
    }

    /// What the tickets keep open when closing the event (R-TKT-16).
    pub fn open_item(&self) -> Option<OpenItem> {
        let count = self.conflict_count();
        (count > 0).then_some(OpenItem::TicketConflicts { count })
    }

    pub(crate) fn compute(
        pricing: &Pricing<'_>,
        settings: TicketSettings,
        imports_by_id: &BTreeMap<ImportId, TicketImport>,
        sales: &BTreeMap<ManualSaleId, ManualSale>,
        cancellations: &BTreeMap<CancellationId, Cancellation>,
        generated: &BTreeMap<Origin, TxnId>,
    ) -> Result<Tickets, DomainError> {
        let tiers = pricing.tiers;
        let imports = by_date(imports_by_id);
        let reckoning = reckon(&imports, cancellations, None);
        let paid_with = methods_of(&imports);

        let mut views = Vec::new();
        for c in cancellations.values() {
            let refund_on = |count| match (tiers.get(&c.tier), &c.terms) {
                (Some(t), Some(r)) => t.refund(r.refund_bp, count),
                _ => Ok(Cents::ZERO),
            };
            let per_ticket = refund_on(1)?;
            let refund = refund_on(c.count)?;
            views.push(CancellationView {
                order: c.order.clone(),
                gone_now: reckoning.gone.get(&c.id).copied().unwrap_or(0),
                per_ticket,
                refund,
                payer: c.terms.as_ref().and_then(|r| {
                    r.payer
                        .or(default_payer(c, sales, &paid_with, pricing.methods))
                }),
                txn: generated
                    .get(&Origin::TicketRefund { cancellation: c.id })
                    .copied(),
                cancellation: c.clone(),
            });
        }

        let current = figures_at(pricing, &imports, sales, cancellations, None)?;
        let figures = current
            .per_tier
            .iter()
            .filter_map(|(id, figures)| {
                let tier = tiers.get(id)?.clone();
                Some(TierFigures {
                    tier,
                    figures: *figures,
                })
            })
            .collect();
        let conflicts = order_conflicts(
            &reckoning,
            &imports,
            cancellations,
            &paid_with,
            pricing.methods,
        );
        let sales_points = sales_over_time(pricing, &imports, sales, cancellations)?;

        let summaries = imports
            .iter()
            .map(|i| {
                let counts: Vec<TierCount> = i
                    .counts()
                    .into_iter()
                    .map(|(tier, count)| TierCount { tier, count })
                    .collect();
                ImportSummary {
                    import: (*i).clone(),
                    tickets: counts.iter().map(|c| c.count).sum(),
                    counts,
                }
            })
            .collect();

        let mut per_method: BTreeMap<MethodId, (u32, Cents, Cents)> = current
            .per_method
            .iter()
            .map(|(m, money)| (*m, (money.counts.values().sum(), money.gross, money.fees)))
            .collect();
        let mut sold = Sold {
            per_method: BTreeMap::new(),
            in_orders: current.per_method.values().map(|m| m.in_orders).sum(),
            orders: current.per_method.values().map(|m| m.orders).sum(),
        };
        let mut manual_sales = Vec::new();
        for s in sales.values() {
            if s.draft.count > 0 {
                sold.orders += 1;
                sold.in_orders += s.draft.count;
            }
            let (gross, fees) = match tiers.get(&s.draft.tier) {
                Some(t) => (t.gross(s.draft.count)?, sale_fees(s, pricing)?),
                None => (Cents::ZERO, Cents::ZERO),
            };
            let sum = per_method.entry(s.draft.method).or_default();
            *sum = (
                sum.0 + s.draft.count,
                sum.1.checked_add(gross)?,
                sum.2.checked_add(fees)?,
            );
            manual_sales.push(ManualSaleView {
                sale: s.clone(),
                gross,
                fees,
                txn: generated.get(&Origin::TicketSale { sale: s.id }).copied(),
            });
        }
        manual_sales.sort_by_key(|s| (s.sale.draft.date, s.sale.id));

        let methods = pricing
            .methods
            .values()
            .map(|m| {
                let (tickets, gross, fees) = per_method.get(&m.id).copied().unwrap_or_default();
                MethodFigures {
                    method: m.clone(),
                    tickets,
                    gross,
                    fees,
                }
            })
            .collect();
        let order_ids = order_ids(imports_by_id);
        sold.per_method = per_method.iter().map(|(m, (n, _, _))| (*m, *n)).collect();
        let fee_mix = fee_mix(
            pricing.methods,
            settings.planned_order_size,
            &sold,
            order_ids,
        );

        Ok(Tickets {
            tiers: figures,
            total: current.total,
            imports: summaries,
            manual_sales,
            conflicts,
            order_ids,
            cancellations: views,
            sales: sales_points,
            methods,
            expected_fee: expected_rate(pricing.methods, settings.shop_fee, &fee_mix),
            fee_mix,
            paid_with: paid_with
                .into_iter()
                .map(|((order, tier), method)| OrderMethod {
                    order,
                    tier,
                    method,
                })
                .collect(),
        })
    }
}

/// What the money of tickets depends on besides the tickets themselves.
#[derive(Clone, Copy)]
pub(crate) struct Pricing<'a> {
    pub tiers: &'a BTreeMap<TierId, Tier>,
    pub methods: &'a BTreeMap<MethodId, PaymentMethod>,
    pub shop_fee: ShopFee,
}

/// The sheet's tickets of one payment method: the latest import and its cancelled tickets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MethodMoney {
    pub counts: BTreeMap<TierId, u32>,
    pub gross: Cents,
    pub fees: Cents,
    /// Orders with order IDs and sold tickets, and those tickets.
    pub orders: u32,
    pub in_orders: u32,
}

/// Ticket figures at one moment: per tier in creation order, in total, and the sheet's per
/// payment method.
pub(crate) struct TicketFigures {
    pub per_tier: Vec<(TierId, TicketTotals)>,
    pub total: TicketTotals,
    pub per_method: BTreeMap<MethodId, MethodMoney>,
}

/// The method each order's tickets of a tier were last paid with, through `imports` in the order
/// of [`by_date`]. An order that left the sheet keeps the method it last had.
pub(crate) fn methods_of(imports: &[&TicketImport]) -> BTreeMap<(String, TierId), MethodId> {
    let mut out = BTreeMap::new();
    for import in imports {
        for o in &import.orders {
            out.insert((o.order.clone(), o.tier), o.method);
        }
    }
    out
}

/// The payment fee of a manual sale: one payment, without the shop fee.
pub(crate) fn sale_fees(sale: &ManualSale, pricing: &Pricing<'_>) -> Result<Cents, DomainError> {
    let method = pricing
        .methods
        .get(&sale.draft.method)
        .ok_or(DomainError::UnknownMethod)?;
    let payment = Payment {
        method,
        order: true,
        shop: false,
        tickets: vec![(sale.draft.tier, sale.draft.count)],
    };
    Ok(try_sum(payment_fees(
        &payment,
        pricing.tiers,
        pricing.shop_fee,
    )?)?)
}

/// Tickets and money per tier, in creation order, in total, and per payment method, with the
/// sheets known at one moment: `imports` in the order of [`by_date`], and manual sales and
/// refunds up to `until`.
pub(crate) fn figures_at(
    pricing: &Pricing<'_>,
    imports: &[&TicketImport],
    sales: &BTreeMap<ManualSaleId, ManualSale>,
    cancellations: &BTreeMap<CancellationId, Cancellation>,
    until: Option<Date>,
) -> Result<TicketFigures, DomainError> {
    let tiers = pricing.tiers;
    let by_then = |date: Date| until.is_none_or(|d| date <= d);
    let reckoning = reckon(imports, cancellations, until);
    let sheet = imports.last().map(|i| i.counts()).unwrap_or_default();

    // The sheet's sold tickets, per order and tier with their method: the latest import and the
    // cancelled tickets that left it. They are paid per order, or per ticket without order IDs.
    let paid_with = methods_of(imports);
    let mut sold: BTreeMap<(String, TierId), (MethodId, u32)> = BTreeMap::new();
    for o in imports
        .last()
        .map(|i| i.orders.as_slice())
        .unwrap_or_default()
    {
        sold.insert((o.order.clone(), o.tier), (o.method, o.count));
    }
    for (key, count) in &reckoning.cancelled_orders {
        let method = *paid_with.get(key).ok_or(DomainError::UnknownMethod)?;
        sold.entry(key.clone()).or_insert((method, 0)).1 += count;
    }
    let mut payments: BTreeMap<(&str, MethodId), Vec<(TierId, u32)>> = BTreeMap::new();
    for ((order, tier), (method, count)) in &sold {
        payments
            .entry((order.as_str(), *method))
            .or_default()
            .push((*tier, *count));
    }
    let mut fees: BTreeMap<TierId, Cents> = BTreeMap::new();
    let mut per_method: BTreeMap<MethodId, MethodMoney> = BTreeMap::new();
    for ((order, method), tickets) in payments {
        let m = pricing
            .methods
            .get(&method)
            .ok_or(DomainError::UnknownMethod)?;
        let payment = Payment {
            method: m,
            order: order != NO_ORDER,
            shop: true,
            tickets,
        };
        let paid = payment_fees(&payment, tiers, pricing.shop_fee)?;
        let money = per_method.entry(method).or_default();
        let count: u32 = payment.tickets.iter().map(|(_, n)| n).sum();
        if payment.order && count > 0 {
            money.orders += 1;
            money.in_orders += count;
        }
        for ((tier, count), fee) in payment.tickets.iter().zip(paid) {
            let gross = tiers
                .get(tier)
                .ok_or(DomainError::UnknownTier)?
                .gross(*count)?;
            *money.counts.entry(*tier).or_insert(0) += count;
            money.gross = money.gross.checked_add(gross)?;
            money.fees = money.fees.checked_add(fee)?;
            let sum = fees.entry(*tier).or_default();
            *sum = sum.checked_add(fee)?;
        }
    }

    let mut manual: BTreeMap<TierId, u32> = BTreeMap::new();
    for s in sales.values().filter(|s| by_then(s.draft.date)) {
        *manual.entry(s.draft.tier).or_insert(0) += s.draft.count;
        let sum = fees.entry(s.draft.tier).or_default();
        *sum = sum.checked_add(sale_fees(s, pricing)?)?;
    }
    let mut unresolved: BTreeMap<TierId, u32> = BTreeMap::new();
    for ((_, tier), (count, _)) in &reckoning.unresolved {
        *unresolved.entry(*tier).or_insert(0) += count;
    }
    let mut refunds: BTreeMap<TierId, Cents> = BTreeMap::new();
    for c in cancellations.values() {
        let Some(terms) = c.terms.filter(|t| by_then(t.date)) else {
            continue;
        };
        let refund = match tiers.get(&c.tier) {
            Some(t) => t.refund(terms.refund_bp, c.count)?,
            None => Cents::ZERO,
        };
        let sum = refunds.entry(c.tier).or_default();
        *sum = sum.checked_add(refund)?;
    }

    let mut figures = Vec::new();
    for t in tiers.values() {
        let in_sheet = sheet.get(&t.id).copied().unwrap_or(0);
        let cancelled = reckoning.cancelled.get(&t.id).copied().unwrap_or(0);
        let manual = manual.get(&t.id).copied().unwrap_or(0);
        let sold = in_sheet + cancelled + manual;
        let gross = t.gross(sold)?;
        let fees = fees.get(&t.id).copied().unwrap_or_default();
        let refunds = refunds.get(&t.id).copied().unwrap_or_default();
        figures.push((
            t.id,
            TicketTotals {
                sheet: in_sheet,
                cancelled,
                manual,
                sold,
                // A cancellation can be dated before its manual sale.
                places: sold.saturating_sub(reckoning.freed.get(&t.id).copied().unwrap_or(0)),
                unresolved: unresolved.get(&t.id).copied().unwrap_or(0),
                gross,
                fees,
                refunds,
                net: gross.checked_sub(fees)?.checked_sub(refunds)?,
            },
        ));
    }
    let sum = |f: fn(&TicketTotals) -> Cents| try_sum(figures.iter().map(|(_, t)| f(t)));
    let count = |f: fn(&TicketTotals) -> u32| figures.iter().map(|(_, t)| f(t)).sum();
    let total = TicketTotals {
        sheet: count(|t| t.sheet),
        cancelled: count(|t| t.cancelled),
        manual: count(|t| t.manual),
        sold: count(|t| t.sold),
        places: count(|t| t.places),
        unresolved: count(|t| t.unresolved),
        gross: sum(|t| t.gross)?,
        fees: sum(|t| t.fees)?,
        refunds: sum(|t| t.refunds)?,
        net: sum(|t| t.net)?,
    };
    Ok(TicketFigures {
        per_tier: figures,
        total,
        per_method,
    })
}

/// What the sheets had brought in, net of fees, per account the money arrives in, from each
/// import on: oldest first, by the import's date. Refunds are apart, with their own dates.
pub(crate) fn sheet_income(
    pricing: &Pricing<'_>,
    imports: &BTreeMap<ImportId, TicketImport>,
    cancellations: &BTreeMap<CancellationId, Cancellation>,
) -> Result<BTreeMap<AccountId, Vec<(Date, Cents)>>, DomainError> {
    let imports = by_date(imports);
    let accounts: BTreeSet<AccountId> = pricing
        .methods
        .values()
        .filter_map(|m| m.draft.account)
        .collect();
    let mut out: BTreeMap<AccountId, Vec<(Date, Cents)>> = BTreeMap::new();
    for i in 0..imports.len() {
        let date = imports[i].date;
        let figures = figures_at(
            pricing,
            &imports[..=i],
            &BTreeMap::new(),
            cancellations,
            Some(date),
        )?;
        let mut net: BTreeMap<AccountId, Cents> =
            accounts.iter().map(|a| (*a, Cents::ZERO)).collect();
        for (method, money) in &figures.per_method {
            let Some(account) = pricing.methods.get(method).and_then(|m| m.draft.account) else {
                continue;
            };
            let sum = net.entry(account).or_default();
            *sum = sum.checked_add(money.gross.checked_sub(money.fees)?)?;
        }
        for (account, income) in net {
            out.entry(account).or_default().push((date, income));
        }
    }
    Ok(out)
}

/// Who pays a refund nobody chose a payer for: whoever received the money (R-TKT-15), the
/// account of the order's payment method or the destination of a manual sale.
pub(crate) fn default_payer(
    c: &Cancellation,
    sales: &BTreeMap<ManualSaleId, ManualSale>,
    paid_with: &BTreeMap<(String, TierId), MethodId>,
    methods: &BTreeMap<MethodId, PaymentMethod>,
) -> Option<AccountId> {
    match (c.sale, &c.order) {
        (Some(sale), _) => sales.get(&sale).map(|s| s.draft.destination),
        (None, Some(order)) => paid_with
            .get(&(order.clone(), c.tier))
            .and_then(|m| methods.get(m))
            .and_then(|m| m.draft.account),
        (None, None) => None,
    }
}

/// Groups what is unresolved by order, with the cancellations waiting for it and the tiers the
/// order gained meanwhile.
fn order_conflicts(
    reckoning: &Reckoning,
    imports: &[&TicketImport],
    cancellations: &BTreeMap<CancellationId, Cancellation>,
    paid_with: &BTreeMap<(String, TierId), MethodId>,
    methods: &BTreeMap<MethodId, PaymentMethod>,
) -> Vec<OrderConflict> {
    let mut conflicts: BTreeMap<&str, OrderConflict> = BTreeMap::new();
    for ((order, tier), (count, since)) in &reckoning.unresolved {
        let mut left = *count;
        let mut matches = Vec::new();
        for c in cancellations.values() {
            let free = c.count - c.gone;
            let Some(terms) = c.terms.as_ref().filter(|_| {
                free > 0 && left > 0 && c.tier == *tier && c.order.as_ref() == Some(order)
            }) else {
                continue;
            };
            let count = free.min(left);
            left -= count;
            matches.push(ConflictMatch {
                cancellation: c.id,
                count,
                refund_bp: terms.refund_bp,
            });
        }
        conflicts
            .entry(order)
            .or_insert_with(|| OrderConflict {
                order: order.clone(),
                removed: Vec::new(),
                added: Vec::new(),
            })
            .removed
            .push(RemovedTickets {
                tier: *tier,
                count: *count,
                since: *since,
                matches,
                payer: paid_with
                    .get(&(order.clone(), *tier))
                    .and_then(|m| methods.get(m))
                    .and_then(|m| m.draft.account),
            });
    }

    let latest = imports.last().copied();
    for (order, conflict) in &mut conflicts {
        // The import before the one that last removed something.
        let since = conflict
            .removed
            .iter()
            .filter_map(|r| imports.iter().position(|i| i.id == r.since))
            .max();
        let before = since.and_then(|at| at.checked_sub(1)).map(|at| imports[at]);
        let of = |i: Option<&TicketImport>, tier: TierId| {
            i.into_iter()
                .flat_map(|i| &i.orders)
                .find(|o| o.tier == tier && o.order == *order)
                .map_or(0, |o| o.count)
        };
        let tiers: BTreeSet<TierId> = latest
            .into_iter()
            .flat_map(|i| &i.orders)
            .filter(|o| o.order == *order)
            .map(|o| o.tier)
            .collect();
        // Without order IDs a tier that grew just sold more: it says nothing about the removal.
        if *order == NO_ORDER {
            continue;
        }
        conflict.added = tiers
            .into_iter()
            .filter(|tier| !conflict.removed.iter().any(|r| r.tier == *tier))
            .filter_map(|tier| {
                let count = of(latest, tier).saturating_sub(of(before, tier));
                (count > 0).then_some(TierCount { tier, count })
            })
            .collect();
    }
    conflicts.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tier(id: i64, name: &str, aliases: &[&str]) -> (TierId, Tier) {
        let id = TierId(id);
        let tier = Tier {
            id,
            draft: TierDraft {
                name: name.into(),
                price: Cents::new(3200).unwrap(),
                quota: None,
                aliases: aliases.iter().map(|a| (*a).into()).collect(),
            },
        };
        (id, tier)
    }

    fn sheet(rows: &[(&str, &str)]) -> TicketBatch {
        TicketBatch {
            source: "tickets.ods".into(),
            sha256: "ab".into(),
            tickets: rows
                .iter()
                .map(|(tier, order)| BatchTicket {
                    tier: (*tier).into(),
                    order: Some((*order).into()),
                    method: None,
                })
                .collect(),
        }
    }

    fn methods() -> BTreeMap<MethodId, PaymentMethod> {
        let draft = crate::payments::PaymentMethodDraft {
            name: "Default".into(),
            aliases: Vec::new(),
            fixed: Cents::ZERO,
            fee_bp: 0,
            charged_per: crate::payments::ChargedPer::Order,
            account: None,
            planned_bp: 0,
        };
        let paypal = crate::payments::PaymentMethodDraft {
            name: "PayPal".into(),
            aliases: vec!["PP".into()],
            ..draft.clone()
        };
        BTreeMap::from([
            (
                MethodId(1),
                PaymentMethod {
                    id: MethodId(1),
                    draft,
                },
            ),
            (
                MethodId(2),
                PaymentMethod {
                    id: MethodId(2),
                    draft: paypal,
                },
            ),
        ])
    }

    #[test]
    fn rows_count_per_order_and_tier_through_aliases() {
        let tiers = BTreeMap::from([tier(1, "Regular", &["Normal"]), tier(2, "Early Bird", &[])]);
        let o = orders(
            &sheet(&[
                ("regular", "1"),
                ("Normal", "1"),
                ("Early Bird", "1"),
                ("VIP", "2"),
                ("vip", "3"),
            ]),
            &tiers,
            &methods(),
            Some(MethodId(1)),
        );
        assert_eq!(
            o.orders,
            [
                OrderCount {
                    order: "1".into(),
                    tier: TierId(1),
                    method: MethodId(1),
                    count: 2
                },
                OrderCount {
                    order: "1".into(),
                    tier: TierId(2),
                    method: MethodId(1),
                    count: 1
                },
            ]
        );
        assert_eq!(
            o.unknown,
            [UnknownTier {
                name: "VIP".into(),
                rows: 2
            }]
        );
    }

    #[test]
    fn removals_are_found_per_order_even_when_the_tier_grows() {
        let tiers = BTreeMap::from([tier(1, "Regular", &[])]);
        let first = TicketImport {
            id: ImportId(1),
            filename: "a.ods".into(),
            sha256: "aa".into(),
            imported_at: OffsetDateTime::UNIX_EPOCH,
            date: OffsetDateTime::UNIX_EPOCH.date(),
            orders: orders(
                &sheet(&[("Regular", "1"), ("Regular", "1"), ("Regular", "2")]),
                &tiers,
                &methods(),
                Some(MethodId(1)),
            )
            .orders,
        };
        // Order 1 lost a ticket, order 3 bought two: the tier grows by one.
        let p = preview(
            &sheet(&[
                ("Regular", "1"),
                ("Regular", "2"),
                ("Regular", "3"),
                ("Regular", "3"),
            ]),
            &tiers,
            &methods(),
            Some(MethodId(1)),
            Some(&first),
            true,
        );
        assert_eq!(
            p.tiers,
            [TierChange {
                tier: TierId(1),
                before: 3,
                after: 4,
                added: 2,
                removed: 1
            }]
        );
        assert_eq!(
            p.removed,
            [OrderChange {
                order: "1".into(),
                tier: TierId(1),
                before: 2,
                after: 1
            }]
        );
        assert_eq!(p.previous, Some(ImportId(1)));
        assert!(!p.same_file);
    }

    #[test]
    fn names_and_aliases_are_unique_across_tiers() {
        let tiers = BTreeMap::from([tier(1, "Regular", &["Normal"])]);
        let draft = |name: &str, aliases: &[&str]| TierDraft {
            name: name.into(),
            price: Cents::new(1800).unwrap(),
            quota: Some(10),
            aliases: aliases.iter().map(|a| (*a).into()).collect(),
        };
        let field = |r: Result<TierDraft, DomainError>| r.unwrap_err().field().map(str::to_owned);
        assert_eq!(
            field(clean_tier(draft("normal", &[]), None, &tiers)),
            Some("name".into())
        );
        assert_eq!(
            field(clean_tier(draft("Reduced", &["x", "NORMAL"]), None, &tiers)),
            Some("aliases[1]".into())
        );
        // Its own name and repeated aliases are dropped.
        let ok = clean_tier(
            draft(" Reduced ", &["reduced", "Erm.", "erm."]),
            None,
            &tiers,
        )
        .unwrap();
        assert_eq!(ok.name, "Reduced");
        assert_eq!(ok.aliases, ["Erm."]);
        // A tier may keep its own names.
        assert!(clean_tier(draft("Regular", &["Normal"]), Some(TierId(1)), &tiers).is_ok());
    }

    #[test]
    fn a_tier_rounds_its_refund_on_each_ticket() {
        let tier = Tier {
            id: TierId(1),
            draft: TierDraft {
                name: "Early Bird".into(),
                price: Cents::new(2_500).unwrap(),
                quota: None,
                aliases: Vec::new(),
            },
        };
        assert_eq!(tier.gross(3).unwrap().get(), 7_500);
        // 6,255 € rounds to 6,26 € on each ticket, not 18,765 € to 18,77 € on the three.
        assert_eq!(tier.refund(2_502, 3).unwrap().get(), 1_878);
        assert_eq!(tier.refund(2_502, 1).unwrap().get(), 626);
    }

    #[test]
    fn payment_methods_come_from_the_sheet_or_the_default() {
        let tiers = BTreeMap::from([tier(1, "Regular", &[])]);
        let row = |order: &str, method: Option<&str>| BatchTicket {
            tier: "Regular".into(),
            order: Some(order.into()),
            method: method.map(Into::into),
        };
        let batch = TicketBatch {
            source: "s".into(),
            sha256: "ab".into(),
            tickets: vec![
                row("1", Some("pp")),
                row("1", Some(" PayPal ")),
                row("2", None),
                row("2", Some("")),
                row("3", Some("Card")),
                row("4", Some("PayPal")),
                row("4", None),
            ],
        };
        let o = orders(&batch, &tiers, &methods(), Some(MethodId(1)));
        let paid: Vec<_> = o
            .orders
            .iter()
            .map(|o| (o.order.as_str(), o.method))
            .collect();
        assert_eq!(paid[..2], [("1", MethodId(2)), ("2", MethodId(1))]);
        assert_eq!(o.defaulted, 3);
        assert_eq!(
            o.unknown_methods,
            [UnknownTier {
                name: "Card".into(),
                rows: 1
            }]
        );
        // Order 4 was paid two ways.
        assert_eq!(o.mixed, ["4"]);
    }
}
