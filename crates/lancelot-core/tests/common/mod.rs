//! Helpers shared by the integration tests.
#![allow(dead_code)]

pub mod mock;
// Needs proptest. The dev bridge includes this file for the example event, without it.
#[cfg(test)]
pub mod world;

use lancelot_core::*;
use time::{Date, Month, OffsetDateTime};

/// An amount written as the treasurer would type it, e.g. `eur("312,40")`.
pub fn eur(text: &str) -> Cents {
    parse_amount(text, NumberFormat::De, true).unwrap().cents
}

/// A day in June 2026, the month of the example event.
/// A ticket sheet's tickets, read with the usual columns.
pub fn batch(name: &str, data: &[u8]) -> TicketBatch {
    let columns = ["Ticket".to_owned(), "Order ID".to_owned()];
    TicketBatch::from_table(read_table(name, data, &columns, NumberFormat::De).unwrap())
}

pub fn june(day: u8) -> Date {
    Date::from_calendar_date(2026, Month::June, day).unwrap()
}

/// The accounts of the example event.
pub fn two_accounts() -> Vec<AccountDraft> {
    vec![
        AccountDraft {
            name: "Bank account".into(),
            asset_type: AssetType::Bank,
        },
        AccountDraft {
            name: "Cash box".into(),
            asset_type: AssetType::Cash,
        },
    ]
}

pub fn new_book() -> Book {
    let details = EventDetails {
        currency: Default::default(),
        name: "Summer Festival 2026".into(),
        starts_on: Some(june(12)),
        ends_on: Some(june(14)),
        location: None,
        notes: None,
    };
    Book::new(details, &two_accounts()).unwrap()
}

pub fn draft(description: &str, entry: Entry) -> TxnDraft {
    TxnDraft {
        date: june(13),
        description: description.into(),
        counterparty: None,
        notes: None,
        entry,
        total: None,
        due: None,
    }
}

pub fn split(account: AccountId, amount: &str) -> SplitLine {
    SplitLine {
        account,
        amount: eur(amount),
        budget_line: None,
        cost_centre: None,
    }
}

pub fn asset(book: &Book, name: &str) -> AccountId {
    book.account_by_name(AccountKind::Asset, name).unwrap().id
}

pub fn role(book: &Book, role: Role) -> AccountId {
    book.account_by_role(role).unwrap().id
}

pub fn category(book: &Book, kind: AccountKind, name: &str) -> AccountId {
    book.account_by_name(kind, name).unwrap().id
}

pub fn expense(book: &Book, name: &str) -> AccountId {
    category(book, AccountKind::Expense, name)
}

pub fn income(book: &Book, name: &str) -> AccountId {
    category(book, AccountKind::Income, name)
}

pub fn person(book: &mut Book, name: &str) -> AccountId {
    book.add_person(name, Person::default()).unwrap()
}

/// Saves a transaction and returns its id, failing the test on any error.
pub fn save(book: &mut Book, description: &str, entry: Entry) -> TxnId {
    book.save_txn(&draft(description, entry), None).unwrap().id
}

/// The sum of all raw balances. Always zero.
pub fn raw_sum(book: &Book) -> i64 {
    book.accounts()
        .map(|a| book.ledger().raw_balance(a.id).get())
        .sum()
}

/// A fixed point in time during the example event.
pub fn now() -> OffsetDateTime {
    june(14).with_hms(18, 0, 0).unwrap().assume_utc()
}

/// Records a made-up receipt on a transaction.
pub fn attach(book: &mut Book, txn: TxnId) -> AttachmentId {
    book.add_attachment(txn, "receipt.jpg", "image/jpeg", 1024, "00", now())
        .unwrap()
}

/// The event's default payment method.
pub fn default_method(book: &Book) -> MethodId {
    book.ticket_settings().default_method.unwrap()
}

/// Its default payment method's draft.
pub fn default_draft(book: &Book) -> PaymentMethodDraft {
    book.payment_method(default_method(book))
        .unwrap()
        .draft
        .clone()
}

/// A payment method that charges `fee_bp` per ticket, as a tier's fee did, with its money in the
/// default method's account.
pub fn card(book: &mut Book, fee_bp: u32) -> MethodId {
    book.add_payment_method(PaymentMethodDraft {
        name: "Card".into(),
        fee_bp,
        charged_per: ChargedPer::Ticket,
        ..default_draft(book)
    })
    .unwrap()
}

/// The batch with the tickets labelled `tier`, in any case, paid with `method`.
pub fn paid(mut batch: TicketBatch, tier: &str, method: &str) -> TicketBatch {
    for t in &mut batch.tickets {
        if t.tier.trim().eq_ignore_ascii_case(tier) {
            t.method = Some(method.into());
        }
    }
    batch
}
