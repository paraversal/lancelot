//! Sales over time, imports in date order, places against the quota and break-even (R-TKT-8,
//! R-TKT-9).

mod common;

use common::*;
use lancelot_core::*;
use proptest::prelude::*;

fn tier(name: &str, price: &str, quota: Option<u32>) -> TierDraft {
    TierDraft {
        name: name.into(),
        price: eur(price),
        quota,
        aliases: Vec::new(),
    }
}

/// Early Bird at 25 € and Regular at 32 € with 10 places. Regular tickets from the sheet are
/// paid by card, at 2,5 % a ticket.
fn with_tiers() -> (Book, TierId, TierId) {
    let mut book = new_book();
    card(&mut book, 250);
    let early = book.add_tier(tier("Early Bird", "25", None)).unwrap();
    let regular = book.add_tier(tier("Regular", "32", Some(10))).unwrap();
    (book, early, regular)
}

fn sheet(name: &str, rows: &[(&str, &str)]) -> TicketBatch {
    let mut text = String::from("Order ID,Ticket\n");
    for (order, tier) in rows {
        text.push_str(&format!("{order},{tier}\n"));
    }
    batch(name, text.as_bytes())
}

/// Imports the rows. Where the book has a Card method, the orders with a Regular ticket are paid
/// with it.
fn import(book: &mut Book, day: u8, rows: &[(&str, &str)]) -> ImportId {
    let mut s = sheet(&format!("tickets-{day}.csv"), rows);
    if book.payment_methods().any(|m| m.draft.name == "Card") {
        let by_card: Vec<_> = rows
            .iter()
            .filter(|(_, tier)| *tier == "Regular")
            .map(|(order, _)| Some((*order).to_owned()))
            .collect();
        for t in &mut s.tickets {
            if by_card.contains(&t.order) {
                t.method = Some("Card".into());
            }
        }
    }
    book.import_tickets(&s, june(day), now()).unwrap()
}

fn terms(refund_bp: u32, day: u8) -> RefundTerms {
    RefundTerms {
        refund_bp,
        date: june(day),
        payer: None,
    }
}

fn refund(count: u32, refund_bp: u32, day: u8) -> Resolution {
    Resolution::Refund {
        count,
        terms: terms(refund_bp, day),
        note: None,
    }
}

fn sale(book: &mut Book, tier: TierId, count: u32, day: u8) -> ManualSaleId {
    let destination = person(book, &format!("Seller {day}"));
    book.add_manual_sale(ManualSaleDraft {
        method: default_method(book),
        tier,
        count,
        destination,
        date: june(day),
        reference: None,
    })
    .unwrap()
}

fn figures(book: &Book, id: TierId) -> TicketTotals {
    book.tickets()
        .tiers
        .iter()
        .find(|t| t.tier.id == id)
        .unwrap()
        .figures
}

// --- imports in date order -------------------------------------------------------------------

#[test]
fn a_file_imported_after_the_fact_takes_its_place_in_the_past() {
    let (mut book, _, regular) = with_tiers();
    let june_9 = import(
        &mut book,
        9,
        &[("1", "Regular"), ("2", "Regular"), ("3", "Regular")],
    );

    // The preview counts from the import before its date, and says it won't be current.
    let old = sheet("old.csv", &[("1", "Regular")]);
    let preview = book.preview_import(&old, june(2));
    assert_eq!(preview.previous, None);
    assert!(!preview.current);
    assert!(preview.removed.is_empty());
    let june_2 = book.import_tickets(&old, june(2), now()).unwrap();

    // The later file stays current: same income, no conflicts.
    assert_eq!(book.latest_import().unwrap().id, june_9);
    assert_eq!(figures(&book, regular).sold, 3);
    assert!(book.tickets().conflicts.is_empty());
    assert_eq!(
        book.tickets()
            .imports
            .iter()
            .map(|i| i.import.id)
            .collect::<Vec<_>>(),
        [june_2, june_9]
    );
    let sold: Vec<u32> = book.tickets().sales.iter().map(|p| p.total.sold).collect();
    assert_eq!(sold, [1, 3]);

    // A file dated last is current, and counts from the one before it.
    let new = sheet("new.csv", &[("1", "Regular"), ("2", "Regular")]);
    let preview = book.preview_import(&new, june(16));
    assert_eq!(preview.previous, Some(june_9));
    assert!(preview.current);
    assert_eq!(preview.removed.len(), 1);
}

#[test]
fn changing_a_date_can_change_the_current_import() {
    let (mut book, _, regular) = with_tiers();
    let first = import(&mut book, 2, &[("1", "Regular")]);
    let second = import(&mut book, 9, &[("1", "Regular"), ("2", "Regular")]);
    assert_eq!(figures(&book, regular).sold, 2);

    // Order 2 now leaves the sheet in the later import: a conflict, and not sold until resolved.
    book.set_import_date(first, june(12)).unwrap();
    assert_eq!(book.latest_import().unwrap().id, first);
    assert_eq!(figures(&book, regular).sold, 1);
    assert_eq!(figures(&book, regular).unresolved, 1);

    book.set_import_date(second, june(13)).unwrap();
    assert_eq!(book.latest_import().unwrap().id, second);
    assert_eq!(figures(&book, regular).sold, 2);
    assert_eq!(figures(&book, regular).unresolved, 0);
}

#[test]
fn imports_on_one_day_count_in_the_order_they_came() {
    let (mut book, _, regular) = with_tiers();
    import(&mut book, 2, &[("1", "Regular")]);
    let s = sheet("same-day.csv", &[("1", "Regular"), ("2", "Regular")]);
    let preview = book.preview_import(&s, june(2));
    assert!(preview.current);
    book.import_tickets(&s, june(2), now()).unwrap();
    assert_eq!(figures(&book, regular).sold, 2);
}

// --- places against the quota ----------------------------------------------------------------

#[test]
fn a_cancelled_ticket_frees_its_place_and_keeps_its_income() {
    let (mut book, _, regular) = with_tiers();
    import(
        &mut book,
        1,
        &[("1", "Regular"), ("1", "Regular"), ("2", "Regular")],
    );
    import(&mut book, 2, &[("1", "Regular"), ("2", "Regular")]);
    book.resolve_conflict("1", regular, refund(1, 5000, 3))
        .unwrap();

    // Half the price stays income, the ticket stays sold, but the place is free again.
    let t = figures(&book, regular);
    assert_eq!(t.sold, 3);
    assert_eq!(t.places, 2);
    assert_eq!(t.gross, eur("96"));
    assert_eq!(t.refunds, eur("16"));
}

#[test]
fn a_refund_of_nothing_frees_the_place_too() {
    let (mut book, _, regular) = with_tiers();
    import(&mut book, 1, &[("1", "Regular"), ("2", "Regular")]);
    import(&mut book, 2, &[("2", "Regular")]);
    book.resolve_conflict("1", regular, refund(1, 0, 3))
        .unwrap();
    let t = figures(&book, regular);
    assert_eq!((t.sold, t.places, t.refunds), (2, 1, Cents::ZERO));
}

#[test]
fn a_correction_was_never_sold_and_takes_no_place() {
    let (mut book, _, regular) = with_tiers();
    import(&mut book, 1, &[("1", "Regular"), ("2", "Regular")]);
    import(&mut book, 2, &[("2", "Regular")]);
    book.resolve_conflict(
        "1",
        regular,
        Resolution::Correction {
            count: 1,
            note: None,
        },
    )
    .unwrap();
    let t = figures(&book, regular);
    assert_eq!((t.sold, t.places), (1, 1));
}

#[test]
fn cancelling_a_ticket_still_in_the_sheet_or_a_manual_sale_frees_its_place() {
    let (mut book, _, regular) = with_tiers();
    import(&mut book, 1, &[("1", "Regular"), ("2", "Regular")]);
    let door = sale(&mut book, regular, 3, 2);
    book.add_cancellation(CancellationDraft {
        source: CancellationSource::Order {
            order: "1".into(),
            tier: regular,
        },
        count: 1,
        terms: terms(5000, 3),
        note: None,
    })
    .unwrap();
    book.add_cancellation(CancellationDraft {
        source: CancellationSource::Sale { sale: door },
        count: 2,
        terms: terms(10_000, 3),
        note: None,
    })
    .unwrap();
    let t = figures(&book, regular);
    assert_eq!((t.sold, t.places), (5, 2));
}

#[test]
fn a_cancellation_of_tickets_gone_without_a_resolution_frees_nothing_twice() {
    let (mut book, _, regular) = with_tiers();
    import(&mut book, 1, &[("1", "Regular"), ("2", "Regular")]);
    book.add_cancellation(CancellationDraft {
        source: CancellationSource::Order {
            order: "1".into(),
            tier: regular,
        },
        count: 1,
        terms: terms(5000, 1),
        note: None,
    })
    .unwrap();
    // Order 1 leaves: until it's confirmed the ticket isn't sold, so it has no place to free.
    import(&mut book, 2, &[("2", "Regular")]);
    let t = figures(&book, regular);
    assert_eq!((t.sold, t.unresolved, t.places), (1, 1, 1));
}

// --- sales over time -------------------------------------------------------------------------

#[test]
fn the_curve_follows_the_imports_and_its_tickets_in_time() {
    let (mut book, early, regular) = with_tiers();
    let first = import(&mut book, 1, &[("1", "Regular"), ("2", "Early Bird")]);
    sale(&mut book, early, 2, 3);
    let second = import(
        &mut book,
        5,
        &[("2", "Early Bird"), ("3", "Regular"), ("4", "Regular")],
    );
    // Order 1 left in the second import; the refund came later.
    book.resolve_conflict("1", regular, refund(1, 10_000, 7))
        .unwrap();
    sale(&mut book, early, 1, 9);

    let sales = &book.tickets().sales;
    let points: Vec<_> = sales
        .iter()
        .map(|p| (p.date, p.import, p.total.sold, p.total.places))
        .collect();
    assert_eq!(
        points,
        [
            (june(1), Some(first), 2, 2),
            // Sold counts the cancelled ticket from the import it left; its place is held until
            // the day it was cancelled.
            (june(5), Some(second), 6, 6),
            (june(9), None, 7, 6),
        ]
    );

    // Money at each point: the refund only from its date on.
    assert_eq!(sales[1].total.refunds, Cents::ZERO);
    assert_eq!(sales[2].total.refunds, eur("32"));

    // Per tier, in creation order.
    let per_tier: Vec<u32> = sales[1].tiers.iter().map(|t| t.figures.sold).collect();
    assert_eq!(per_tier, [3, 3]);

    // The curve ends on today's figures.
    let last = sales.last().unwrap();
    assert_eq!(last.total, book.tickets().total);
    assert_eq!(last.tiers[1].figures, figures(&book, regular));
}

#[test]
fn manual_sales_alone_make_a_curve() {
    let (mut book, early, _) = with_tiers();
    assert!(book.tickets().sales.is_empty());
    sale(&mut book, early, 2, 3);
    sale(&mut book, early, 1, 5);
    let sales = &book.tickets().sales;
    assert_eq!(sales.len(), 1);
    assert_eq!((sales[0].date, sales[0].total.sold), (june(5), 3));
}

#[test]
fn order_ids_stay_out_of_the_sales_over_time() {
    let (mut book, _, _) = with_tiers();
    import(&mut book, 1, &[("ORDER-4711", "Regular")]);
    let json = serde_json::to_string(&book.tickets().sales).unwrap();
    assert!(!json.contains("ORDER-4711"));
}

// --- profitability ---------------------------------------------------------------------------

/// A budget of 1.000 € for the kitchen, with `rows` of Regular sold at 32 € less 0,80 €.
fn with_budget(rows: &[(&str, &str)]) -> (Book, TierId, TierId) {
    let (mut book, early, regular) = with_tiers();
    let kitchen = expense(&book, "Kitchen");
    book.add_budget_line(BudgetLineDraft {
        cost_centre: None,
        category: kitchen,
        description: "Food".into(),
        estimate: Estimate::Amount {
            amount: eur("1.000"),
        },
        complete: false,
    })
    .unwrap();
    if !rows.is_empty() {
        import(&mut book, 1, rows);
    }
    (book, early, regular)
}

#[test]
fn there_is_no_break_even_without_a_budget_or_after_closing() {
    let (book, _, _) = with_tiers();
    assert_eq!(book.profitability(), None);
    let (mut budgeted, _, _) = with_budget(&[]);
    assert!(budgeted.profitability().is_some());
    let accepted = budgeted
        .open_items()
        .into_iter()
        .map(|item| BlockerOverride {
            item,
            note: "not counted".into(),
        })
        .collect();
    budgeted.close(accepted, now()).unwrap();
    assert_eq!(budgeted.profitability(), None);
}

#[test]
fn break_even_counts_tickets_overall_and_per_tier() {
    let (book, early, regular) = with_budget(&[("1", "Regular"), ("2", "Regular")]);
    let p = book.profitability().unwrap();

    // Tickets bring in 2 × 31,20 €, the kitchen will cost 1.000 €.
    assert_eq!(p.projected, eur("-937,60"));
    assert_eq!(p.projected, book.budget().result.forecast);
    assert_eq!(p.gap, eur("937,60"));
    // 937,60 € at an average of 31,20 € is 30,05…
    assert_eq!(p.tickets, Some(31));

    // Per tier, the price less the fee expected on a ticket: both tickets sold were paid by
    // card, so the next one is expected to be too, at 2,5 %.
    assert_eq!(
        book.tickets().expected_fee,
        FeeRate {
            fixed: Cents::ZERO,
            fee_bp: 250
        }
    );
    let early = p.tiers.iter().find(|t| t.tier == early).unwrap();
    assert_eq!(
        (early.net_price, early.tickets, early.left),
        (eur("24,37"), 39, None)
    );
    // The quota of 10 has 8 places left: this tier alone cannot do it.
    let regular = p.tiers.iter().find(|t| t.tier == regular).unwrap();
    assert_eq!(
        (regular.net_price, regular.tickets, regular.left),
        (eur("31,20"), 31, Some(8))
    );
}

#[test]
fn a_refund_lowers_the_average_and_gives_the_place_back() {
    let (mut book, _, regular) = with_budget(&[("1", "Regular"), ("2", "Regular")]);
    import(&mut book, 2, &[("2", "Regular")]);
    book.resolve_conflict("1", regular, refund(1, 10_000, 3))
        .unwrap();
    let p = book.profitability().unwrap();
    // Net 2 × 32 − 2 × 0,80 − 32 = 30,40 € over 2 sold; the gap is 969,60 €.
    assert_eq!(p.gap, eur("969,60"));
    assert_eq!(p.tickets, Some(64));
    let t = p.tiers.iter().find(|t| t.tier == regular).unwrap();
    assert_eq!(t.left, Some(9));
}

#[test]
fn nothing_sold_uses_the_average_of_the_tiers_and_free_tiers_count_for_nothing() {
    let (mut book, _, _) = with_budget(&[]);
    let free = book.add_tier(tier("Helper", "0", None)).unwrap();
    let p = book.profitability().unwrap();
    // 1.000 € at the average of 25 € and 31,20 € is 35,58…
    assert_eq!(p.tickets, Some(36));
    assert!(p.tiers.iter().all(|t| t.tier != free));
    assert_eq!(p.tiers.len(), 2);
}

#[test]
fn everything_refunded_falls_back_on_the_average_of_the_tiers() {
    let (mut book, _, regular) = with_budget(&[("1", "Regular")]);
    import(&mut book, 2, &[]);
    book.resolve_conflict("1", regular, refund(1, 10_000, 3))
        .unwrap();
    // The ticket brought in 32 € − 0,80 € − 32 €: nothing to take an average from. The tiers
    // bring in 24,37 € and 31,20 € after the card's 2,5 %.
    let p = book.profitability().unwrap();
    assert_eq!(book.tickets().total.net, eur("-0,80"));
    assert_eq!(p.gap, eur("1.000,80"));
    assert_eq!(p.tickets, Some(37));
}

/// A budget of 1.000 € and no tiers yet.
fn budget_only() -> Book {
    let mut book = new_book();
    let kitchen = expense(&book, "Kitchen");
    book.add_budget_line(BudgetLineDraft {
        cost_centre: None,
        category: kitchen,
        description: "Food".into(),
        estimate: Estimate::Amount {
            amount: eur("1.000"),
        },
        complete: false,
    })
    .unwrap();
    book
}

#[test]
fn without_tiers_or_with_only_free_ones_there_is_no_count() {
    let mut book = budget_only();
    let p = book.profitability().unwrap();
    assert_eq!(
        (p.gap, p.tickets, p.places_left),
        (eur("1.000"), None, None)
    );

    book.add_tier(tier("Helper", "0", None)).unwrap();
    let p = book.profitability().unwrap();
    assert_eq!((p.tickets, p.places_left), (None, None));
    assert!(p.tiers.is_empty());
}

#[test]
fn places_left_add_up_only_when_every_paying_tier_has_a_quota() {
    // Early Bird has no quota, so places are not limited.
    let (book, _, _) = with_budget(&[("1", "Regular"), ("2", "Regular")]);
    assert_eq!(book.profitability().unwrap().places_left, None);

    let mut book = budget_only();
    book.add_tier(tier("Regular", "32", Some(10))).unwrap();
    book.add_tier(tier("Supporter", "45", Some(5))).unwrap();
    // A free tier without a quota changes nothing: its places close no gap.
    book.add_tier(tier("Helper", "0", None)).unwrap();
    import(&mut book, 1, &[("1", "Regular"), ("2", "Regular")]);
    assert_eq!(book.profitability().unwrap().places_left, Some(13));
}

#[test]
fn a_forecast_that_is_not_negative_needs_no_more_tickets() {
    let rows: Vec<(String, &str)> = (0..40).map(|i| (i.to_string(), "Regular")).collect();
    let rows: Vec<(&str, &str)> = rows.iter().map(|(o, t)| (o.as_str(), *t)).collect();
    let (book, _, _) = with_budget(&rows);
    let p = book.profitability().unwrap();
    assert_eq!(p.projected, eur("248"));
    assert_eq!((p.gap, p.tickets), (Cents::ZERO, Some(0)));
    assert!(p.tiers.is_empty());
}

#[test]
fn estimates_on_the_ticket_categories_do_not_count_the_money_twice() {
    let (mut book, _, regular) = with_tiers();
    import(&mut book, 1, &[("1", "Regular"), ("2", "Regular")]);
    let fees = role(&book, Role::TicketFees);
    let tickets = role(&book, Role::Tickets);
    let plan = |category, description: &str, amount: &str| BudgetLineDraft {
        cost_centre: None,
        category,
        description: description.into(),
        estimate: Estimate::Amount {
            amount: eur(amount),
        },
        complete: false,
    };
    let fee_line = book.add_budget_line(plan(fees, "Fees", "50")).unwrap();
    let income_line = book
        .add_budget_line(plan(tickets, "Tickets", "5.000"))
        .unwrap();

    assert_eq!(figures(&book, regular).net, eur("62,40"));
    assert_eq!(book.budget().line(fee_line).unwrap().forecast, Cents::ZERO);
    assert_eq!(
        book.budget().line(income_line).unwrap().forecast,
        Cents::ZERO
    );
    // The estimates stay for plan vs actual, and the forecast is what the tickets brought in.
    assert_eq!(book.budget().line(fee_line).unwrap().estimate, eur("50"));
    assert_eq!(book.budget().result.forecast, eur("62,40"));
}

// --- whatever the data -----------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Whatever the sheets, their dates, the manual sales and the resolutions: the curve is in
    /// date order and ends on today's figures, and places never exceed what was sold.
    #[test]
    fn the_curve_ends_on_the_current_figures(
        sheets in prop::collection::vec(
            (prop::collection::vec((0..4u8, 0..2u8), 0..8), 1..28u8), 1..5),
        sales in prop::collection::vec((0..2u8, 1..4u32, 1..28u8), 0..4),
        refunds in prop::collection::vec((0..=10_000u32, 1..28u8), 0..8),
    ) {
        let (mut book, early, regular) = with_tiers();
        let mut refunds = refunds.into_iter();
        for (rows, day) in &sheets {
            let rows: Vec<(String, &str)> = rows
                .iter()
                .map(|(o, t)| (format!("O{o}"), if *t == 0 { "Early Bird" } else { "Regular" }))
                .collect();
            let rows: Vec<(&str, &str)> = rows.iter().map(|(o, t)| (o.as_str(), *t)).collect();
            import(&mut book, *day, &rows);
            let open: Vec<(String, TierId, u32)> = book
                .tickets()
                .conflicts
                .iter()
                .flat_map(|c| c.removed.iter().map(|r| (c.order.clone(), r.tier, r.count)))
                .collect();
            for (order, tier, count) in open {
                let Some((bp, day)) = refunds.next() else { break };
                book.resolve_conflict(&order, tier, refund(count, bp, day)).unwrap();
            }
        }
        for (i, (tier, count, day)) in sales.iter().enumerate() {
            let tier = if *tier == 0 { early } else { regular };
            let destination = person(&mut book, &format!("Seller {i}"));
            let id = book.add_manual_sale(ManualSaleDraft {
                method: default_method(&book),
                tier, count: *count, destination, date: june(*day), reference: None,
            }).unwrap();
            if let Some((bp, day)) = refunds.next() {
                book.add_cancellation(CancellationDraft {
                    source: CancellationSource::Sale { sale: id },
                    count: 1,
                    terms: terms(bp, day),
                    note: None,
                }).unwrap();
            }
        }

        let tickets = book.tickets();
        let last = tickets.sales.last().unwrap();
        prop_assert_eq!(last.total, tickets.total);
        for (point, current) in last.tiers.iter().zip(&tickets.tiers) {
            prop_assert_eq!(point.tier, current.tier.id);
            prop_assert_eq!(point.figures, current.figures);
        }
        prop_assert!(tickets.sales.windows(2).all(|w| w[0].date <= w[1].date));
        prop_assert!(tickets.sales.iter().all(|p| p.total.places <= p.total.sold));
    }

    /// The projected result is the Overview's forecast, and the break-even count is exact.
    #[test]
    fn break_even_is_the_smallest_count_that_closes_the_gap(
        rows in prop::collection::vec(0..6u8, 1..10),
        estimate in 1i64..1_000_000,
    ) {
        let (mut book, _, regular) = with_tiers();
        let kitchen = expense(&book, "Kitchen");
        book.add_budget_line(BudgetLineDraft {
            cost_centre: None,
            category: kitchen,
            description: "Food".into(),
            estimate: Estimate::Amount { amount: Cents::new(estimate).unwrap() },
            complete: false,
        }).unwrap();
        let rows: Vec<String> = rows.iter().map(|o| format!("O{o}")).collect();
        let rows: Vec<(&str, &str)> = rows.iter().map(|o| (o.as_str(), "Regular")).collect();
        import(&mut book, 1, &rows);

        let p = book.profitability().unwrap();
        prop_assert_eq!(p.projected, book.budget().result.forecast);
        let tier = p.tiers.iter().find(|t| t.tier == regular);
        if p.projected.is_negative() {
            let t = tier.unwrap();
            let worth = |n: u32| t.net_price.get() * i64::from(n);
            prop_assert!(worth(t.tickets) >= p.gap.get());
            prop_assert!(worth(t.tickets - 1) < p.gap.get());
        } else {
            prop_assert!(tier.is_none());
            prop_assert_eq!(p.tickets, Some(0));
        }
    }
}

// --- fees on ticket income -------------------------------------------------------------------

fn line(category: AccountId, description: &str, estimate: Estimate) -> BudgetLineDraft {
    BudgetLineDraft {
        cost_centre: None,
        category,
        description: description.into(),
        estimate,
        complete: false,
    }
}

#[test]
fn fees_on_ticket_income_follow_the_income_lines_and_the_mix() {
    let (mut book, _, _) = with_tiers();
    let tickets = role(&book, Role::Tickets);
    // 100 tickets at 25 €, and 640 € at the tiers' average of 28,50 €: 22,46 tickets.
    book.add_budget_line(line(
        tickets,
        "Early birds",
        Estimate::Quantity {
            quantity: 100,
            unit_price: eur("25"),
            per: Vec::new(),
        },
    ))
    .unwrap();
    book.add_budget_line(line(
        tickets,
        "At the door",
        Estimate::Amount { amount: eur("640") },
    ))
    .unwrap();
    let fees = book.plan_ticket_fees().unwrap();
    assert_eq!(
        book.budget().ticket_income,
        PlannedTickets {
            tickets: 12_246,
            gross: eur("3.140")
        }
    );
    // Nothing sold or planned: half by card at 2,5 %, 1,25 % of 3.140 €.
    assert_eq!(book.budget().line(fees).unwrap().estimate, eur("39,25"));

    // A fixed 0,40 € on half the tickets adds 0,20 € × 122,46.
    let card = book
        .payment_methods()
        .find(|m| m.draft.name == "Card")
        .unwrap()
        .clone();
    book.update_payment_method(
        card.id,
        PaymentMethodDraft {
            fixed: eur("0,40"),
            ..card.draft
        },
    )
    .unwrap();
    assert_eq!(book.budget().line(fees).unwrap().estimate, eur("63,74"));

    // Once tickets sell, the mix is what sold: Regular by card.
    import(&mut book, 1, &[("1", "Regular")]);
    assert!(book.tickets().fee_mix.actual);
    assert_eq!(
        book.tickets().expected_fee,
        FeeRate {
            fixed: eur("0,40"),
            fee_bp: 250
        }
    );
    // 0,40 € × 122,46 + 2,5 % of 3.140 € = 48,98 € + 78,50 €.
    assert_eq!(book.budget().line(fees).unwrap().estimate, eur("127,48"));
}

#[test]
fn fees_on_ticket_income_are_planned_once_on_the_fee_category() {
    let (mut book, _, _) = with_tiers();
    let kitchen = expense(&book, "Kitchen");
    assert_eq!(
        book.add_budget_line(line(kitchen, "Fees", Estimate::TicketFees)),
        Err(DomainError::TicketFeesEstimate)
    );
    book.plan_ticket_fees().unwrap();
    let fees = role(&book, Role::TicketFees);
    assert_eq!(
        book.plan_ticket_fees(),
        Err(DomainError::TicketFeesEstimate)
    );
    assert_eq!(
        book.add_budget_line(line(fees, "More fees", Estimate::TicketFees)),
        Err(DomainError::TicketFeesEstimate)
    );
    // Without ticket income lines there is nothing to pay fees on.
    assert_eq!(book.budget().expense.estimate, Cents::ZERO);
}
