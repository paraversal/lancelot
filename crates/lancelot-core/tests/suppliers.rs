//! Suppliers and their invoices: an expense a supplier paid is an invoice the event has not paid
//! yet, and paying the supplier pays its oldest invoices first.

mod common;

use common::*;
use lancelot_core::*;
use tempfile::TempDir;

fn supplier(book: &mut Book, name: &str) -> AccountId {
    book.add_supplier(name, Person::default()).unwrap()
}

fn invoice(book: &mut Book, supplier: AccountId, amount: &str, day: u8, due: Option<u8>) -> TxnId {
    let food = expense(book, "Kitchen");
    let mut d = draft(
        "Catering",
        Entry::Expense {
            payer: supplier,
            lines: vec![split(food, amount)],
        },
    );
    d.date = june(day);
    d.due = due.map(june);
    book.save_txn(&d, None).unwrap().id
}

fn pay(book: &mut Book, supplier: AccountId, amount: &str) -> TxnId {
    let bank = asset(book, "Bank account");
    save(
        book,
        "Invoice payment",
        Entry::Settle {
            person: supplier,
            account: bank,
            amount: eur(amount),
            direction: SettleDirection::Reimburse,
        },
    )
}

#[test]
fn an_invoice_costs_the_event_before_it_is_paid() {
    let mut book = new_book();
    let metro = supplier(&mut book, "Metro");
    let txn = invoice(&mut book, metro, "480", 10, Some(24));

    assert_eq!(book.ledger().result(), eur("-480"));
    let s = book.ledger().supplier(metro).unwrap();
    assert_eq!(
        (s.invoiced, s.paid, s.net, s.status),
        (eur("480"), eur("0"), eur("480"), PersonStatus::Owed)
    );
    let money = book.ledger().where_the_money_is();
    assert_eq!(money.owed_to_suppliers, eur("480"));
    assert_eq!(money.total, book.ledger().result());

    let open = book.ledger().open_invoices();
    assert_eq!(open.len(), 1);
    assert_eq!(
        (open[0].txn, open[0].due, open[0].open),
        (txn, Some(june(24)), eur("480"))
    );
    assert!(book.open_items().contains(&OpenItem::UnpaidInvoice {
        txn,
        supplier: metro,
        open: eur("480"),
    }));
}

#[test]
fn payments_pay_the_oldest_invoice_first() {
    let mut book = new_book();
    let metro = supplier(&mut book, "Metro");
    let later = invoice(&mut book, metro, "200", 12, None);
    let first = invoice(&mut book, metro, "300", 5, Some(20));
    pay(&mut book, metro, "350");

    let open = book.ledger().open_invoices();
    assert_eq!(open.len(), 1, "{open:?}");
    assert_eq!((open[0].txn, open[0].open), (later, eur("150")));
    assert!(!open.iter().any(|i| i.txn == first));
    assert_eq!(book.ledger().supplier(metro).unwrap().net, eur("150"));

    pay(&mut book, metro, "150");
    assert!(book.ledger().open_invoices().is_empty());
    assert!(
        !book
            .open_items()
            .iter()
            .any(|i| matches!(i, OpenItem::UnpaidInvoice { .. }))
    );
    assert_eq!(
        book.ledger().where_the_money_is().owed_to_suppliers,
        eur("0")
    );
}

#[test]
fn paying_too_much_leaves_a_credit_with_the_supplier() {
    let mut book = new_book();
    let metro = supplier(&mut book, "Metro");
    invoice(&mut book, metro, "100", 5, None);
    let saved = book
        .save_txn(
            &draft(
                "Invoice payment",
                Entry::Settle {
                    person: metro,
                    account: asset(&book, "Bank account"),
                    amount: eur("120"),
                    direction: SettleDirection::Reimburse,
                },
            ),
            None,
        )
        .unwrap();
    assert!(matches!(
        saved.warnings.as_slice(),
        [Warning::SettleExceedsBalance { .. }]
    ));
    assert!(book.ledger().open_invoices().is_empty());
    assert!(book.open_items().contains(&OpenItem::SupplierCredit {
        supplier: metro,
        net: eur("-20"),
    }));
    let money = book.ledger().where_the_money_is();
    assert_eq!(money.credit_with_suppliers, eur("20"));
    assert_eq!(money.total, book.ledger().result());
}

#[test]
fn invoices_without_a_due_date_come_last() {
    let mut book = new_book();
    let metro = supplier(&mut book, "Metro");
    let undated = invoice(&mut book, metro, "10", 1, None);
    let late = invoice(&mut book, metro, "10", 2, Some(30));
    let soon = invoice(&mut book, metro, "10", 3, Some(15));
    let order: Vec<TxnId> = book
        .ledger()
        .open_invoices()
        .iter()
        .map(|i| i.txn)
        .collect();
    assert_eq!(order, vec![soon, late, undated]);
}

#[test]
fn only_an_invoice_keeps_a_due_date() {
    let mut book = new_book();
    let food = expense(&book, "Kitchen");
    let bank = asset(&book, "Bank account");
    let mut d = draft(
        "Paid at once",
        Entry::Expense {
            payer: bank,
            lines: vec![split(food, "10")],
        },
    );
    d.due = Some(june(20));
    let id = book.save_txn(&d, None).unwrap().id;
    assert_eq!(book.txn(id).unwrap().due, None);
}

#[test]
fn suppliers_stay_out_of_the_people_and_the_payout_list() {
    let mut book = new_book();
    let metro = supplier(&mut book, "Metro");
    invoice(&mut book, metro, "480", 10, None);
    assert!(book.ledger().person(metro).is_none());
    assert!(book.payouts().payouts.is_empty());
    let snapshot = EventSnapshot::new(&book);
    assert!(snapshot.persons.is_empty());
    assert_eq!(snapshot.suppliers.len(), 1);
    assert_eq!(snapshot.suppliers[0].summary.net, eur("480"));
    assert_eq!(snapshot.suppliers[0].entries.len(), 1);
    assert_eq!(snapshot.open_invoices.len(), 1);
}

#[test]
fn an_invoice_payment_shows_as_a_settle() {
    let mut book = new_book();
    let metro = supplier(&mut book, "Metro");
    invoice(&mut book, metro, "480", 10, None);
    let paid = pay(&mut book, metro, "480");
    let txn = book.txn(paid).unwrap();
    assert!(matches!(
        entry_of(txn, &book.accounts().map(|a| (a.id, a.clone())).collect()),
        Some(Entry::Settle {
            direction: SettleDirection::Reimburse,
            ..
        })
    ));
}

#[test]
fn suppliers_and_due_dates_survive_reopening() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("invoices.lancelot");
    let (mut store, _) = Store::create(
        &path,
        new_book().event().details.clone(),
        &two_accounts(),
        StoreOptions::default(),
    )
    .unwrap();
    let details = Person {
        iban: Some(validate_iban("DE89 3704 0044 0532 0130 00").unwrap()),
        ..Person::default()
    };
    let metro = store.change(|b| b.add_supplier("Metro", details)).unwrap();
    let txn = store
        .change(|b| Ok(invoice(b, metro, "480", 10, Some(24))))
        .unwrap();
    let book = store.book().clone();
    drop(store);

    let (reopened, report) = Store::open(&path, StoreOptions::default()).unwrap();
    assert!(report.is_clean(), "{report:?}");
    assert_eq!(reopened.book(), &book);
    assert_eq!(reopened.book().txn(txn).unwrap().due, Some(june(24)));
    assert_eq!(
        reopened.book().account(metro).unwrap().kind,
        AccountKind::Supplier
    );
}
