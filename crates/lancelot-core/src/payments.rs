//! Payment methods and the fees on tickets: how a ticket was paid, where its money arrives, and
//! what the payment provider and the ticket shop keep (requirements §5.6, R-TKT-10).
//!
//! Every fee is computed here, in integer cents, half-up to the cent (R-COR-6).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::error::DomainError;
use crate::model::{Account, AccountId, AccountKind, MethodId, TierId};
use crate::money::{BP_FULL, Cents, MoneyError, allocate_by, percent_bp};
use crate::tickets::{Tier, same_name};

/// What a payment method's fixed fee is charged on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, TS, Deserialize)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum ChargedPer {
    /// Once per payment: an order of the sheet, or a manual sale. Without order IDs there are no
    /// orders, and every ticket counts as its own payment.
    #[default]
    Order,
    /// Once per ticket.
    Ticket,
}

/// A way tickets are paid, such as PayPal or a bank transfer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS, Deserialize)]
#[ts(export)]
pub struct PaymentMethod {
    pub id: MethodId,
    #[serde(flatten)]
    pub draft: PaymentMethodDraft,
}

/// What the payment method form fills in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS, Deserialize)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct PaymentMethodDraft {
    pub name: String,
    /// Other names the sheet's payment column uses for it. Its own name always matches.
    pub aliases: Vec<String>,
    /// The fixed part of the fee, charged once per order or per ticket.
    pub fixed: Cents,
    /// The percentage of the gross price, in basis points: `299` is 2,99 %.
    pub fee_bp: u32,
    pub charged_per: ChargedPer,
    /// The asset account its money arrives in. Needed only to import tickets paid this way.
    pub account: Option<AccountId>,
    /// Its planned share of the tickets, in basis points, for planning only (R-BUD-5). The shares
    /// of all methods are normalised; when all are 0, the methods count equally.
    pub planned_bp: u32,
}

impl PaymentMethod {
    /// Whether `name` from the sheet means this method: its name or one of its aliases, ignoring
    /// case and surrounding spaces.
    pub fn matches(&self, name: &str) -> bool {
        std::iter::once(&self.draft.name)
            .chain(&self.draft.aliases)
            .any(|n| same_name(n, name))
    }
}

/// What the ticket shop keeps of every ticket sold through the sheet, whatever it was paid with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, TS, Deserialize)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ShopFee {
    pub fixed: Cents,
    /// In basis points of the ticket's price.
    pub fee_bp: u32,
}

impl ShopFee {
    pub fn is_zero(self) -> bool {
        self.fixed.is_zero() && self.fee_bp == 0
    }
}

/// Tickets paid in one go: an order of the sheet with its method, or a manual sale.
pub(crate) struct Payment<'a> {
    pub method: &'a PaymentMethod,
    /// A real order: one fixed fee for all of it when the method charges per order. False for a
    /// sheet without order IDs, where every ticket counts as its own payment.
    pub order: bool,
    /// Whether it was sold through the ticket shop, so the shop fee applies.
    pub shop: bool,
    /// Tickets per tier.
    pub tickets: Vec<(TierId, u32)>,
}

/// The fees of one payment, per tier in the order of `payment.tickets`. A ticket that costs
/// nothing pays no fee, and a fixed fee per order is shared out over the tiers by their gross.
pub(crate) fn payment_fees(
    payment: &Payment<'_>,
    tiers: &BTreeMap<TierId, Tier>,
    shop: ShopFee,
) -> Result<Vec<Cents>, DomainError> {
    let m = &payment.method.draft;
    let mut prices = Vec::new();
    let mut grosses = Vec::new();
    for (tier, count) in &payment.tickets {
        let price = tiers.get(tier).ok_or(DomainError::UnknownTier)?.draft.price;
        prices.push(price);
        grosses.push(price.checked_mul(i64::from(*count))?);
    }
    let per_ticket = |fixed: Cents, bp: u32| -> Result<Vec<Cents>, MoneyError> {
        prices
            .iter()
            .zip(&payment.tickets)
            .map(|(price, (_, count))| {
                if price.is_positive() {
                    fixed
                        .checked_add(percent_bp(*price, bp)?)?
                        .checked_mul(i64::from(*count))
                } else {
                    Ok(Cents::ZERO)
                }
            })
            .collect()
    };

    let mut fees = if payment.order && m.charged_per == ChargedPer::Order {
        let gross = crate::money::try_sum(grosses.iter().copied())?;
        if gross.is_positive() {
            let fee = m.fixed.checked_add(percent_bp(gross, m.fee_bp)?)?;
            allocate_by(fee, &grosses)?
        } else {
            vec![Cents::ZERO; grosses.len()]
        }
    } else {
        per_ticket(m.fixed, m.fee_bp)?
    };
    if payment.shop && !shop.is_zero() {
        for (fee, extra) in fees.iter_mut().zip(per_ticket(shop.fixed, shop.fee_bp)?) {
            *fee = fee.checked_add(extra)?;
        }
    }
    Ok(fees)
}

/// What one more ticket is expected to cost in fees, as a fixed part and a percentage of its
/// price: the shop fee plus the methods' fees weighted by their planned shares, a fixed fee per
/// order spread over the planned tickets per order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct FeeRate {
    pub fixed: Cents,
    pub fee_bp: u32,
}

impl FeeRate {
    /// The fee on one ticket at `price`. A ticket that costs nothing pays none.
    pub fn fee(self, price: Cents) -> Result<Cents, MoneyError> {
        if price.is_positive() {
            self.fixed.checked_add(percent_bp(price, self.fee_bp)?)
        } else {
            Ok(Cents::ZERO)
        }
    }

    /// The fee on many tickets at once, rounded half-up once: `tickets` in hundredths of a ticket
    /// that bring in `gross` together. What a budget's "Fees on ticket income" comes to (R-BUD-1).
    pub fn on(self, tickets: u64, gross: Cents) -> Result<Cents, MoneyError> {
        let sum = i128::from(self.fixed.get()) * i128::from(tickets) * 100
            + i128::from(gross.get()) * i128::from(self.fee_bp);
        let cents = (sum + 5000).div_euclid(10_000);
        Cents::new(i64::try_from(cents).map_err(|_| MoneyError::Overflow)?)
    }
}

/// What the expected fee is worked out from (R-TKT-9): each method's share of the tickets and the
/// tickets per order. From what has sold once anything has, else from the planned values.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct FeeMix {
    /// Every method in creation order, with its share of the tickets in basis points. The shares
    /// are normalised; when all are 0, the methods count equally.
    pub shares: Vec<MethodShare>,
    /// Tickets per order in hundredths: `150` is 1,5. Always `100` without order IDs, where every
    /// ticket is booked as its own payment.
    pub order_size: u32,
    /// From the tickets sold so far, rather than the planned values.
    pub actual: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct MethodShare {
    pub method: MethodId,
    pub share_bp: u32,
}

/// What has sold, for the mix: tickets per method, and the tickets and payments of real orders
/// (sheet orders with order IDs, and manual sales).
#[derive(Clone, Debug, Default)]
pub(crate) struct Sold {
    pub per_method: BTreeMap<MethodId, u32>,
    pub in_orders: u32,
    pub orders: u32,
}

/// The mix the expected fee uses: what has sold once anything has, else the planned shares and
/// tickets per order. `order_ids` is whether the imports have order IDs, `None` before any.
pub(crate) fn fee_mix(
    methods: &BTreeMap<MethodId, PaymentMethod>,
    planned_order_size: u32,
    sold: &Sold,
    order_ids: Option<bool>,
) -> FeeMix {
    let total: u64 = sold.per_method.values().map(|&n| u64::from(n)).sum();
    let actual = total > 0;
    let shares = methods
        .values()
        .map(|m| MethodShare {
            method: m.id,
            share_bp: if actual {
                let n = u64::from(sold.per_method.get(&m.id).copied().unwrap_or(0));
                u32::try_from((n * u64::from(BP_FULL) * 2 + total) / (total * 2)).unwrap_or(BP_FULL)
            } else {
                m.draft.planned_bp
            },
        })
        .collect();
    let order_size = if order_ids == Some(false) {
        100
    } else if actual && sold.orders > 0 {
        let (n, d) = (u64::from(sold.in_orders) * 100, u64::from(sold.orders));
        u32::try_from((n * 2 + d) / (d * 2))
            .unwrap_or(u32::MAX)
            .max(100)
    } else {
        planned_order_size.max(100)
    };
    FeeMix {
        shares,
        order_size,
        actual,
    }
}

/// The expected fee per ticket for a mix (planning only, R-BUD-5): the shop fee, plus each
/// method's fee weighted by its share, a fixed fee per order spread over the tickets per order.
/// The fixed part and the percentage are each rounded half-up once.
pub(crate) fn expected_rate(
    methods: &BTreeMap<MethodId, PaymentMethod>,
    shop: ShopFee,
    mix: &FeeMix,
) -> FeeRate {
    let weight = |m: &PaymentMethod| {
        mix.shares
            .iter()
            .find(|s| s.method == m.id)
            .map_or(0, |s| i128::from(s.share_bp))
    };
    let total: i128 = methods.values().map(weight).sum();
    let share = |m: &PaymentMethod| -> (i128, i128) {
        if total == 0 {
            (1, methods.len().max(1) as i128)
        } else {
            (weight(m), total)
        }
    };
    let size = i128::from(mix.order_size.max(100));
    // Fixed parts in hundredths of a cent, percentages in hundredths of a basis point, over the
    // shares; then rounded once.
    let (mut fixed, mut bp) = (0i128, 0i128);
    for m in methods.values() {
        let (num, den) = share(m);
        let per_ticket = match m.draft.charged_per {
            ChargedPer::Order => i128::from(m.draft.fixed.get()) * 100 * 100 / size,
            ChargedPer::Ticket => i128::from(m.draft.fixed.get()) * 100,
        };
        fixed += per_ticket * num / den;
        bp += i128::from(m.draft.fee_bp) * 100 * num / den;
    }
    let round = |v: i128| (v + 50) / 100;
    let fixed = i64::try_from(round(fixed)).unwrap_or(0);
    let bp = u32::try_from(round(bp)).unwrap_or(0);
    FeeRate {
        fixed: Cents::new(fixed.saturating_add(shop.fixed.get())).unwrap_or(Cents::ZERO),
        fee_bp: bp.saturating_add(shop.fee_bp),
    }
}

/// Checks a method against the others: a name, a fee below 100 %, a fixed fee and a share that
/// fit, an asset account if any, and names and aliases that no other method uses. Aliases are
/// trimmed and deduplicated.
pub(crate) fn clean_method(
    d: PaymentMethodDraft,
    id: Option<MethodId>,
    methods: &BTreeMap<MethodId, PaymentMethod>,
    accounts: &BTreeMap<AccountId, Account>,
) -> Result<PaymentMethodDraft, DomainError> {
    let name = d.name.trim().to_owned();
    if name.is_empty() {
        return Err(DomainError::EmptyName {
            field: "name".into(),
        });
    }
    if d.fixed.is_negative() {
        return Err(DomainError::NegativeAmount {
            field: "fixed".into(),
        });
    }
    if d.fee_bp >= BP_FULL {
        return Err(DomainError::FeeTooHigh);
    }
    if d.planned_bp > BP_FULL {
        return Err(DomainError::ShareTooHigh);
    }
    if let Some(account) = d.account {
        match accounts.get(&account).map(|a| a.kind) {
            Some(AccountKind::Asset) => {}
            None => {
                return Err(DomainError::UnknownAccount {
                    field: "account".into(),
                });
            }
            Some(_) => {
                return Err(DomainError::WrongAccountKind {
                    field: "account".into(),
                });
            }
        }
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
    let draft = PaymentMethodDraft { name, aliases, ..d };
    for other in methods.values().filter(|m| Some(m.id) != id) {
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

/// A shop fee that fits: not negative, below 100 %.
pub(crate) fn clean_shop_fee(fee: ShopFee) -> Result<ShopFee, DomainError> {
    if fee.fixed.is_negative() {
        return Err(DomainError::NegativeAmount {
            field: "fixed".into(),
        });
    }
    if fee.fee_bp >= BP_FULL {
        return Err(DomainError::FeeTooHigh);
    }
    Ok(fee)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tickets::TierDraft;

    fn c(cents: i64) -> Cents {
        Cents::new(cents).unwrap()
    }

    fn tiers(prices: &[i64]) -> BTreeMap<TierId, Tier> {
        prices
            .iter()
            .enumerate()
            .map(|(i, price)| {
                let id = TierId(i as i64 + 1);
                let draft = TierDraft {
                    name: format!("T{i}"),
                    price: c(*price),
                    quota: None,
                    aliases: Vec::new(),
                };
                (id, Tier { id, draft })
            })
            .collect()
    }

    fn method(fixed: i64, fee_bp: u32, charged_per: ChargedPer) -> PaymentMethod {
        PaymentMethod {
            id: MethodId(1),
            draft: PaymentMethodDraft {
                name: "PayPal".into(),
                aliases: Vec::new(),
                fixed: c(fixed),
                fee_bp,
                charged_per,
                account: None,
                planned_bp: 0,
            },
        }
    }

    fn fees(
        m: &PaymentMethod,
        order: bool,
        shop: ShopFee,
        tickets: &[(i64, u32)],
        prices: &[i64],
    ) -> Vec<i64> {
        let payment = Payment {
            method: m,
            order,
            shop: true,
            tickets: tickets.iter().map(|(t, n)| (TierId(*t), *n)).collect(),
        };
        payment_fees(&payment, &tiers(prices), shop)
            .unwrap()
            .into_iter()
            .map(Cents::get)
            .collect()
    }

    #[test]
    fn a_fixed_fee_per_order_is_charged_once_and_the_percentage_on_the_whole_order() {
        let paypal = method(39, 299, ChargedPer::Order);
        // 2 × 15 € + 1 × 25 €: 0,39 € + 2,99 % of 55 € = 0,39 € + 1,6445 € → 2,03 €, split by gross.
        let f = fees(
            &paypal,
            true,
            ShopFee::default(),
            &[(1, 2), (2, 1)],
            &[1500, 2500],
        );
        assert_eq!(f.iter().sum::<i64>(), 203);
        assert_eq!(f, [111, 92]);
    }

    #[test]
    fn without_orders_or_per_ticket_every_ticket_pays_the_fixed_fee() {
        let per_order = method(39, 299, ChargedPer::Order);
        let per_ticket = method(39, 299, ChargedPer::Ticket);
        // 0,39 € + 0,4485 € → 0,84 € on each of two 15 € tickets.
        assert_eq!(
            fees(&per_order, false, ShopFee::default(), &[(1, 2)], &[1500]),
            [168]
        );
        assert_eq!(
            fees(&per_ticket, true, ShopFee::default(), &[(1, 2)], &[1500]),
            [168]
        );
    }

    #[test]
    fn free_tickets_pay_no_fee() {
        let paypal = method(39, 299, ChargedPer::Order);
        let shop = ShopFee {
            fixed: c(50),
            fee_bp: 100,
        };
        assert_eq!(fees(&paypal, true, shop, &[(1, 3)], &[0]), [0]);
        assert_eq!(fees(&paypal, false, shop, &[(1, 3)], &[0]), [0]);
    }

    #[test]
    fn the_shop_fee_is_added_per_ticket() {
        let transfer = method(0, 0, ChargedPer::Order);
        let shop = ShopFee {
            fixed: c(50),
            fee_bp: 100,
        };
        // 0,50 € + 1 % of 15 € = 0,65 € per ticket.
        assert_eq!(fees(&transfer, true, shop, &[(1, 2)], &[1500]), [130]);
    }

    #[test]
    fn the_expected_rate_weights_the_planned_shares() {
        let mut paypal = method(39, 299, ChargedPer::Order);
        paypal.draft.planned_bp = 7000;
        let mut transfer = method(0, 0, ChargedPer::Order);
        transfer.id = MethodId(2);
        transfer.draft.planned_bp = 3000;
        let methods = BTreeMap::from([(paypal.id, paypal), (transfer.id, transfer)]);
        // 70 % × 0,39 € ÷ 2 tickets per order = 0,1365 € → 0,14 €; 70 % × 2,99 % = 2,093 % → 209.
        let planned = |size| FeeMix {
            shares: methods
                .values()
                .map(|m| MethodShare {
                    method: m.id,
                    share_bp: m.draft.planned_bp,
                })
                .collect(),
            order_size: size,
            actual: false,
        };
        let rate = expected_rate(&methods, ShopFee::default(), &planned(200));
        assert_eq!(
            rate,
            FeeRate {
                fixed: c(14),
                fee_bp: 209
            }
        );
        // Without order IDs every ticket is a payment.
        let rate = expected_rate(&methods, ShopFee::default(), &planned(100));
        assert_eq!(rate.fixed, c(27));
        assert_eq!(rate.fee(c(1500)).unwrap(), c(58));
    }

    #[test]
    fn the_mix_follows_what_has_sold() {
        let mut paypal = method(39, 299, ChargedPer::Order);
        paypal.draft.planned_bp = 10_000;
        let mut transfer = method(0, 0, ChargedPer::Order);
        transfer.id = MethodId(2);
        let methods = BTreeMap::from([(paypal.id, paypal), (transfer.id, transfer)]);
        let share = |mix: &FeeMix, id| mix.shares.iter().find(|s| s.method == id).unwrap().share_bp;

        // Nothing sold: the planned shares and order size.
        let mix = fee_mix(&methods, 150, &Sold::default(), None);
        assert!(!mix.actual);
        assert_eq!((share(&mix, MethodId(1)), mix.order_size), (10_000, 150));

        // 1 of 3 tickets by PayPal, in 2 orders: a third, 1,5 tickets per order.
        let sold = Sold {
            per_method: BTreeMap::from([(MethodId(1), 1), (MethodId(2), 2)]),
            in_orders: 3,
            orders: 2,
        };
        let mix = fee_mix(&methods, 400, &sold, Some(true));
        assert!(mix.actual);
        assert_eq!(share(&mix, MethodId(1)), 3333);
        assert_eq!(share(&mix, MethodId(2)), 6667);
        assert_eq!(mix.order_size, 150);
        // 0,39 € ÷ 1,5 ÷ 3 = 0,0867 € → 0,09 €; 2,99 % ÷ 3 → 1,00 %.
        assert_eq!(
            expected_rate(&methods, ShopFee::default(), &mix),
            FeeRate {
                fixed: c(9),
                fee_bp: 100
            }
        );

        // Without order IDs a ticket is a payment, whatever was planned.
        assert_eq!(fee_mix(&methods, 400, &sold, Some(false)).order_size, 100);
        assert_eq!(
            fee_mix(&methods, 400, &Sold::default(), Some(false)).order_size,
            100
        );
    }

    #[test]
    fn a_rate_on_many_tickets_rounds_once() {
        let rate = FeeRate {
            fixed: c(20),
            fee_bp: 299,
        };
        // 2,5 tickets at 15 €: 0,50 € + 1,12125 € = 1,62 €.
        assert_eq!(rate.on(250, c(3750)).unwrap(), c(162));
        assert_eq!(rate.on(0, Cents::ZERO).unwrap(), Cents::ZERO);
    }

    #[test]
    fn names_and_aliases_are_unique_across_methods() {
        let accounts = BTreeMap::new();
        let mut paypal = method(39, 299, ChargedPer::Order);
        paypal.draft.aliases = vec!["PP".into()];
        let methods = BTreeMap::from([(paypal.id, paypal.clone())]);
        let draft = |name: &str, aliases: &[&str]| PaymentMethodDraft {
            name: name.into(),
            aliases: aliases.iter().map(|a| (*a).into()).collect(),
            ..paypal.draft.clone()
        };
        let field =
            |r: Result<PaymentMethodDraft, DomainError>| r.unwrap_err().field().map(str::to_owned);
        assert_eq!(
            field(clean_method(draft("pp", &[]), None, &methods, &accounts)),
            Some("name".into())
        );
        assert_eq!(
            field(clean_method(
                draft("Card", &["paypal"]),
                None,
                &methods,
                &accounts
            )),
            Some("aliases[0]".into())
        );
        let ok = clean_method(draft(" Card ", &["card", "EC"]), None, &methods, &accounts).unwrap();
        assert_eq!(
            (ok.name.as_str(), ok.aliases.as_slice()),
            ("Card", &["EC".to_owned()][..])
        );
        let mut too_high = draft("Card", &[]);
        too_high.fee_bp = BP_FULL;
        assert_eq!(
            clean_method(too_high, None, &methods, &accounts),
            Err(DomainError::FeeTooHigh)
        );
    }
}
