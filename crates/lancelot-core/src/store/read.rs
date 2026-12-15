//! Reads an event file into [`BookParts`].

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension};

use super::StoreError;
use super::codec::{text_date, text_enum, text_timestamp};
use crate::book::{BookParts, NextIds};
use crate::iban::validate_iban;
use crate::model::{
    Account, AccountId, Assumption, AssumptionId, Attachment, AttachmentId, BudgetLine,
    BudgetLineDraft, BudgetLineId, CancellationId, ClosingCount, CostCentre, CostCentreId,
    Estimate, Event, EventDetails, ImportId, Line, ManualSaleId, MethodId, Origin, Person,
    PluginRecordId, Reconciliation, ReconciliationId, TierId, Txn, TxnId,
};
use crate::money::Cents;
use crate::payments::{ChargedPer, PaymentMethod, PaymentMethodDraft, ShopFee};
use crate::plugin::PluginRecord;
use crate::tickets::{
    Cancellation, ManualSale, ManualSaleDraft, OrderCount, RefundTerms, TicketImport,
    TicketSettings, Tier, TierDraft,
};

pub(crate) fn cents(value: i64) -> Result<Cents, StoreError> {
    Cents::new(value).map_err(|_| StoreError::corrupt(format!("amount out of range: {value}")))
}

pub(crate) fn meta(conn: &Connection, key: &str) -> Result<Option<String>, StoreError> {
    Ok(conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()?)
}

/// The event's UUID, which names its backup folder. Validated, so a damaged file cannot
/// point backups elsewhere.
pub(crate) fn event_uuid(conn: &Connection) -> Result<String, StoreError> {
    let text =
        meta(conn, "event_uuid")?.ok_or_else(|| StoreError::corrupt("missing event_uuid"))?;
    uuid::Uuid::parse_str(&text)
        .map(|u| u.hyphenated().to_string())
        .map_err(|_| StoreError::corrupt("invalid event_uuid"))
}

fn next_id(conn: &Connection, key: &str) -> Result<i64, StoreError> {
    meta(conn, key)?
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| StoreError::corrupt(format!("missing {key}")))
}

pub(crate) fn accounts(conn: &Connection) -> Result<BTreeMap<AccountId, Account>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, kind, name, role, asset_type, net_movement, cost_centre_id FROM account ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, Option<String>>(4)?,
            r.get::<_, bool>(5)?,
            r.get::<_, Option<i64>>(6)?,
        ))
    })?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (id, kind, name, role, asset_type, net_movement, cost_centre) = row?;
        let id = AccountId(id);
        let role = role.as_deref().map(text_enum).transpose()?;
        let asset_type = asset_type.as_deref().map(text_enum).transpose()?;
        out.insert(
            id,
            Account {
                id,
                kind: text_enum(&kind)?,
                name,
                role,
                asset_type,
                net_movement,
                cost_centre: cost_centre.map(CostCentreId),
            },
        );
    }
    Ok(out)
}

/// All transactions with their lines, ordered by id and line position.
pub(crate) fn txns(conn: &Connection) -> Result<Vec<Txn>, StoreError> {
    let mut stmt = conn
        .prepare("SELECT id, kind, date, description, counterparty, notes, origin, origin_id, due_on FROM txn ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            (
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
            ),
            (r.get::<_, String>(6)?, r.get::<_, Option<i64>>(7)?),
            r.get::<_, Option<String>>(8)?,
        ))
    })?;
    let mut txns = BTreeMap::new();
    for row in rows {
        let ((id, kind, date, description, counterparty, notes), origin, due) = row?;
        let origin = match origin {
            (o, None) if o == "manual" => Origin::Manual,
            (o, Some(method)) if o == "ticket_import" => Origin::TicketImport {
                method: MethodId(method),
            },
            (o, Some(sale)) if o == "ticket_sale" => Origin::TicketSale {
                sale: ManualSaleId(sale),
            },
            (o, Some(cancellation)) if o == "ticket_refund" => Origin::TicketRefund {
                cancellation: CancellationId(cancellation),
            },
            (o, _) => {
                return Err(StoreError::corrupt(format!(
                    "transaction {id} has origin `{o}`"
                )));
            }
        };
        let id = TxnId(id);
        txns.insert(
            id,
            Txn {
                id,
                kind: text_enum(&kind)?,
                date: text_date(&date)?,
                description,
                counterparty,
                notes,
                lines: Vec::new(),
                origin,
                due: due.as_deref().map(text_date).transpose()?,
            },
        );
    }

    let mut stmt = conn
        .prepare("SELECT txn_id, account_id, amount, budget_line_id, cost_centre_id FROM line ORDER BY txn_id, position")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, Option<i64>>(3)?,
            r.get::<_, Option<i64>>(4)?,
        ))
    })?;
    for row in rows {
        let (txn, account, amount, budget_line, cost_centre) = row?;
        let txn = txns
            .get_mut(&TxnId(txn))
            .ok_or_else(|| StoreError::corrupt(format!("line of unknown transaction {txn}")))?;
        txn.lines.push(Line {
            account: AccountId(account),
            amount: cents(amount)?,
            budget_line: budget_line.map(BudgetLineId),
            cost_centre: cost_centre.map(CostCentreId),
        });
    }
    Ok(txns.into_values().collect())
}

pub(crate) fn parts(conn: &Connection) -> Result<BookParts, StoreError> {
    let event = conn.query_row(
        "SELECT name, starts_on, ends_on, location, notes, closed_at, default_reimbursement_account_id, closing_overrides,
                tickets_enabled, default_method_id, currency, shop_fixed, shop_fee_bp,
                planned_order_size
         FROM event WHERE id = 1",
        [],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, i64>(6)?,
                r.get::<_, String>(7)?,
                (
                    r.get::<_, bool>(8)?,
                    r.get::<_, Option<i64>>(9)?.map(MethodId),
                    r.get::<_, i64>(11)?,
                    r.get::<_, i64>(12)?,
                    r.get::<_, i64>(13)?,
                ),
                r.get::<_, String>(10)?,
            ))
        },
    )?;
    let (
        name,
        starts_on,
        ends_on,
        location,
        notes,
        closed_at,
        default_account,
        overrides,
        (enabled, default_method, shop_fixed, shop_fee_bp, order_size),
        currency,
    ) = event;
    let ticket_settings = TicketSettings {
        enabled,
        default_method,
        shop_fee: ShopFee {
            fixed: cents(shop_fixed)?,
            fee_bp: count(shop_fee_bp)?,
        },
        planned_order_size: count(order_size)?,
    };
    let event = Event {
        details: EventDetails {
            name,
            currency: text_enum(&currency)?,
            starts_on: starts_on.as_deref().map(text_date).transpose()?,
            ends_on: ends_on.as_deref().map(text_date).transpose()?,
            location,
            notes,
        },
        closed_at: closed_at.as_deref().map(text_timestamp).transpose()?,
        default_reimbursement_account: AccountId(default_account),
        closing_overrides: serde_json::from_str(&overrides)?,
    };

    let mut stmt = conn.prepare(
        "SELECT account_id, holder, iban, bic, other_method, contact, notes FROM person ORDER BY account_id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, Option<String>>(4)?,
            r.get::<_, Option<String>>(5)?,
            r.get::<_, Option<String>>(6)?,
        ))
    })?;
    let mut persons = Vec::new();
    for row in rows {
        let (id, holder, iban, bic, other_method, contact, notes) = row?;
        let iban = iban
            .map(|i| {
                validate_iban(&i)
                    .map_err(|_| StoreError::corrupt(format!("invalid IBAN of person {id}")))
            })
            .transpose()?;
        persons.push((
            AccountId(id),
            Person {
                holder,
                iban,
                bic,
                other_method,
                contact,
                notes,
            },
        ));
    }

    let mut stmt = conn.prepare(
        "SELECT id, txn_id, filename, mime, size, sha256, added_at FROM attachment ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
        ))
    })?;
    let mut attachments = Vec::new();
    for row in rows {
        let (id, txn, filename, mime, size, sha256, added_at) = row?;
        attachments.push(Attachment {
            id: AttachmentId(id),
            txn: TxnId(txn),
            filename,
            mime,
            size: u64::try_from(size)
                .map_err(|_| StoreError::corrupt("negative attachment size"))?,
            sha256,
            added_at: text_timestamp(&added_at)?,
        });
    }

    let mut stmt =
        conn.prepare("SELECT account_id, date, amount FROM closing_count ORDER BY account_id")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })?;
    let mut closing_counts = Vec::new();
    for row in rows {
        let (account, date, amount) = row?;
        closing_counts.push(ClosingCount {
            account: AccountId(account),
            date: text_date(&date)?,
            amount: cents(amount)?,
        });
    }

    let mut per = budget_line_assumptions(conn)?;
    let mut stmt = conn.prepare(
        "SELECT id, category_id, description, amount, quantity, unit_price, complete, cost_centre_id,
                ticket_fees
         FROM budget_line ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<i64>>(3)?,
            r.get::<_, Option<i64>>(4)?,
            r.get::<_, Option<i64>>(5)?,
            r.get::<_, bool>(6)?,
            r.get::<_, Option<i64>>(7)?,
            r.get::<_, bool>(8)?,
        ))
    })?;
    let mut budget_lines = Vec::new();
    for row in rows {
        let (id, category, description, amount, quantity, unit_price, complete, cost_centre, fees) =
            row?;
        let estimate = match (amount, quantity, unit_price) {
            (Some(0), None, None) if fees => Estimate::TicketFees,
            _ if fees => {
                return Err(StoreError::corrupt(format!(
                    "budget line {id} plans ticket fees with an estimate of its own"
                )));
            }
            (Some(amount), None, None) => Estimate::Amount {
                amount: cents(amount)?,
            },
            (None, Some(quantity), Some(unit_price)) => Estimate::Quantity {
                quantity: u32::try_from(quantity).map_err(|_| {
                    StoreError::corrupt(format!("quantity out of range: {quantity}"))
                })?,
                unit_price: cents(unit_price)?,
                per: per.remove(&id).unwrap_or_default(),
            },
            _ => {
                return Err(StoreError::corrupt(format!(
                    "budget line {id} has no estimate"
                )));
            }
        };
        budget_lines.push(BudgetLine {
            id: BudgetLineId(id),
            draft: BudgetLineDraft {
                category: AccountId(category),
                description,
                estimate,
                complete,
                cost_centre: cost_centre.map(CostCentreId),
            },
        });
    }

    if let Some(id) = per.keys().next() {
        return Err(StoreError::corrupt(format!(
            "assumptions for budget line {id}, which has no quantity"
        )));
    }

    let (tiers, imports, manual_sales) = tickets(conn)?;
    let methods = methods(conn)?;
    let cancellations = cancellations(conn)?;

    Ok(BookParts {
        ticket_settings,
        event,
        accounts: accounts(conn)?.into_values().collect(),
        persons,
        txns: txns(conn)?,
        attachments,
        closing_counts,
        reconciliations: reconciliations(conn)?,
        budget_lines,
        assumptions: assumptions(conn)?,
        tiers,
        methods,
        imports,
        manual_sales,
        cancellations,
        cost_centres: cost_centres(conn)?,
        plugin_records: plugin_records(conn)?,
        next: NextIds {
            account: next_id(conn, "next_account_id")?,
            txn: next_id(conn, "next_txn_id")?,
            attachment: next_id(conn, "next_attachment_id")?,
            budget_line: next_id(conn, "next_budget_line_id")?,
            assumption: next_id(conn, "next_assumption_id")?,
            tier: next_id(conn, "next_tier_id")?,
            method: next_id(conn, "next_method_id")?,
            import: next_id(conn, "next_import_id")?,
            manual_sale: next_id(conn, "next_manual_sale_id")?,
            cancellation: next_id(conn, "next_cancellation_id")?,
            cost_centre: next_id(conn, "next_cost_centre_id")?,
            plugin_record: next_id(conn, "next_plugin_record_id")?,
            reconciliation: next_id(conn, "next_reconciliation_id")?,
        },
    })
}

fn assumptions(conn: &Connection) -> Result<Vec<Assumption>, StoreError> {
    let mut stmt = conn.prepare("SELECT id, name, value FROM assumption ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, name, value) = row?;
        out.push(Assumption {
            id: AssumptionId(id),
            name,
            value: u32::try_from(value).map_err(|_| {
                StoreError::corrupt(format!("assumption value out of range: {value}"))
            })?,
        });
    }
    Ok(out)
}

/// The assumptions each budget line's quantity is multiplied by, in order.
fn budget_line_assumptions(
    conn: &Connection,
) -> Result<BTreeMap<i64, Vec<AssumptionId>>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT budget_line_id, assumption_id FROM budget_line_assumption
         ORDER BY budget_line_id, position",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
    let mut out: BTreeMap<i64, Vec<AssumptionId>> = BTreeMap::new();
    for row in rows {
        let (line, assumption) = row?;
        out.entry(line).or_default().push(AssumptionId(assumption));
    }
    Ok(out)
}

fn cost_centres(conn: &Connection) -> Result<Vec<CostCentre>, StoreError> {
    let mut stmt = conn.prepare("SELECT id, name FROM cost_centre ORDER BY id")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (id, name) = row?;
        out.push(CostCentre {
            id: CostCentreId(id),
            name,
        });
    }
    Ok(out)
}

fn reconciliations(conn: &Connection) -> Result<Vec<Reconciliation>, StoreError> {
    let mut stmt =
        conn.prepare("SELECT id, account_id, date, amount FROM reconciliation ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, account, date, amount) = row?;
        out.push(Reconciliation {
            id: ReconciliationId(id),
            account: AccountId(account),
            date: text_date(&date)?,
            amount: cents(amount)?,
        });
    }
    Ok(out)
}

fn plugin_records(conn: &Connection) -> Result<Vec<PluginRecord>, StoreError> {
    let mut stmt =
        conn.prepare("SELECT id, plugin, key, scope, value FROM plugin_record ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, plugin, key, scope, value) = row?;
        out.push(PluginRecord {
            id: PluginRecordId(id),
            plugin,
            key,
            scope: text_enum(&scope)?,
            value: serde_json::from_str(&value)?,
        });
    }
    Ok(out)
}

fn count(value: i64) -> Result<u32, StoreError> {
    u32::try_from(value).map_err(|_| StoreError::corrupt(format!("count out of range: {value}")))
}

type TicketParts = (Vec<Tier>, Vec<TicketImport>, Vec<ManualSale>);

/// Ticket tiers with their aliases, imports with their rows, and manual sales.
fn tickets(conn: &Connection) -> Result<TicketParts, StoreError> {
    let mut aliases: BTreeMap<i64, Vec<String>> = BTreeMap::new();
    let mut stmt =
        conn.prepare("SELECT tier_id, alias FROM ticket_tier_alias ORDER BY tier_id, position")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
        let (tier, alias) = row?;
        aliases.entry(tier).or_default().push(alias);
    }
    let mut stmt = conn.prepare("SELECT id, name, price, quota FROM ticket_tier ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, Option<i64>>(3)?,
        ))
    })?;
    let mut tiers = Vec::new();
    for row in rows {
        let (id, name, price, quota) = row?;
        tiers.push(Tier {
            id: TierId(id),
            draft: TierDraft {
                name,
                price: cents(price)?,
                quota: quota.map(count).transpose()?,
                aliases: aliases.remove(&id).unwrap_or_default(),
            },
        });
    }

    let mut orders: BTreeMap<i64, Vec<OrderCount>> = BTreeMap::new();
    let mut stmt = conn.prepare(
        "SELECT import_id, order_id, tier_id, method_id, count FROM ticket_import_row
         ORDER BY import_id, order_id, tier_id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, i64>(4)?,
        ))
    })?;
    for row in rows {
        let (import, order, tier, method, n) = row?;
        orders.entry(import).or_default().push(OrderCount {
            order,
            tier: TierId(tier),
            method: MethodId(method),
            count: count(n)?,
        });
    }
    let mut stmt = conn
        .prepare("SELECT id, filename, sha256, imported_at, date FROM ticket_import ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;
    let mut imports = Vec::new();
    for row in rows {
        let (id, filename, sha256, imported_at, date) = row?;
        let mut rows = orders.remove(&id).unwrap_or_default();
        // SQLite sorts text by bytes, like Rust, but keep the book's order regardless.
        rows.sort();
        imports.push(TicketImport {
            id: ImportId(id),
            filename,
            sha256,
            imported_at: text_timestamp(&imported_at)?,
            date: text_date(&date)?,
            orders: rows,
        });
    }

    let mut stmt = conn.prepare(
        "SELECT id, tier_id, count, destination_id, date, reference, method_id
         FROM ticket_manual_sale ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, Option<String>>(5)?,
            r.get::<_, i64>(6)?,
        ))
    })?;
    let mut sales = Vec::new();
    for row in rows {
        let (id, tier, n, destination, date, reference, method) = row?;
        sales.push(ManualSale {
            id: ManualSaleId(id),
            draft: ManualSaleDraft {
                tier: TierId(tier),
                count: count(n)?,
                method: MethodId(method),
                destination: AccountId(destination),
                date: text_date(&date)?,
                reference,
            },
        });
    }
    Ok((tiers, imports, sales))
}

/// Payment methods with their aliases.
fn methods(conn: &Connection) -> Result<Vec<PaymentMethod>, StoreError> {
    let mut aliases: BTreeMap<i64, Vec<String>> = BTreeMap::new();
    let mut stmt = conn.prepare(
        "SELECT method_id, alias FROM payment_method_alias ORDER BY method_id, position",
    )?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
        let (method, alias) = row?;
        aliases.entry(method).or_default().push(alias);
    }
    let mut stmt = conn.prepare(
        "SELECT id, name, fixed, fee_bp, charged_per, account_id, planned_bp
         FROM payment_method ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            (r.get::<_, i64>(0)?, r.get::<_, String>(1)?),
            (
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
            ),
            (r.get::<_, Option<i64>>(5)?, r.get::<_, i64>(6)?),
        ))
    })?;
    let mut methods = Vec::new();
    for row in rows {
        let ((id, name), (fixed, fee_bp, charged_per), (account, planned_bp)) = row?;
        let charged_per = match charged_per.as_str() {
            "order" => ChargedPer::Order,
            "ticket" => ChargedPer::Ticket,
            other => {
                return Err(StoreError::corrupt(format!(
                    "payment method {id} is charged per `{other}`"
                )));
            }
        };
        methods.push(PaymentMethod {
            id: MethodId(id),
            draft: PaymentMethodDraft {
                name,
                aliases: aliases.remove(&id).unwrap_or_default(),
                fixed: cents(fixed)?,
                fee_bp: count(fee_bp)?,
                charged_per,
                account: account.map(AccountId),
                planned_bp: count(planned_bp)?,
            },
        });
    }
    Ok(methods)
}

/// Cancellations and corrections: a correction has no refund terms.
fn cancellations(conn: &Connection) -> Result<Vec<Cancellation>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, tier_id, count, order_id, sale_id, gone, note, refund_bp, date, payer_id
         FROM ticket_cancellation ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            (
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<i64>>(4)?,
            ),
            (
                r.get::<_, i64>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<i64>>(7)?,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, Option<i64>>(9)?,
            ),
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let ((id, tier, n, order, sale), (gone, note, refund_bp, date, payer)) = row?;
        let terms = match (refund_bp, date) {
            (Some(refund_bp), Some(date)) => Some(RefundTerms {
                refund_bp: u32::try_from(refund_bp)
                    .map_err(|_| StoreError::corrupt("refund out of range"))?,
                date: text_date(&date)?,
                payer: payer.map(AccountId),
            }),
            _ => None,
        };
        out.push(Cancellation {
            id: CancellationId(id),
            tier: TierId(tier),
            count: count(n)?,
            order,
            sale: sale.map(ManualSaleId),
            gone: count(gone)?,
            note,
            terms,
        });
    }
    Ok(out)
}
