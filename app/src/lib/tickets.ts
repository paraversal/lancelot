// Ticket helpers for the Tickets page. Fees are basis points (R-TKT-10): `250` is 2,5 %. The
// fee field takes a percentage with at most two decimals; the core checks it against the price.
import type { AccountId } from './api/generated/AccountId';
import type { Cents } from './api/generated/Cents';
import type { ChargedPer } from './api/generated/ChargedPer';
import type { EventSnapshot } from './api/generated/EventSnapshot';
import type { FeeRate } from './api/generated/FeeRate';
import type { MethodFigures } from './api/generated/MethodFigures';
import type { PaymentMethod } from './api/generated/PaymentMethod';
import type { PaymentMethodDraft } from './api/generated/PaymentMethodDraft';
import type { ShopFee } from './api/generated/ShopFee';
import type { NumberFormat } from './api/generated/NumberFormat';
import type { SalesPoint } from './api/generated/SalesPoint';
import type { TierFigures } from './api/generated/TierFigures';
import type { TierId } from './api/generated/TierId';
import type { Tickets } from './api/generated/Tickets';
import { formatAmount } from './format';

/**
 * Where tickets of the sheet belong: their order, or the sheet itself when its rows have no order
 * ID. The core keeps those under an empty order.
 */
export const orderName = (order: string) => (order === '' ? 'Sheet' : `Order ${order}`);

/** The payment method of tickets the sheet gives none for; null while tickets are off. */
export function defaultMethod(snapshot: EventSnapshot): MethodFigures | null {
	const id = snapshot.ticketSettings.defaultMethod;
	return snapshot.tickets.methods.find((m) => m.id === id) ?? null;
}

/**
 * The account a refund of an order's tickets of a tier comes from: that of the method the latest
 * sheet with them says they were paid with, else the default method's.
 */
export function orderPayer(
	snapshot: EventSnapshot,
	order: string,
	tier: TierId | null
): AccountId | null {
	const paid = snapshot.tickets.paidWith.find((p) => p.order === order && p.tier === tier);
	const method = paid
		? snapshot.tickets.methods.find((m) => m.id === paid.method)
		: defaultMethod(snapshot);
	return method?.account ?? null;
}

/**
 * `0,39 € + 2,99 % per order`, `2,5 % per ticket` or `No fee`; without `chargedPer`, just the
 * amounts.
 */
export function methodFee(
	fee: { fixed: Cents; feeBp: number; chargedPer?: ChargedPer },
	format: NumberFormat
): string {
	const parts = [
		fee.fixed ? formatAmount(fee.fixed, format) : null,
		fee.feeBp ? formatFee(fee.feeBp, format) : null
	].filter(Boolean);
	if (!parts.length) return 'No fee';
	if (!fee.chargedPer) return parts.join(' + ');
	const per = fee.chargedPer === 'order' && fee.fixed ? ' per order' : ' per ticket';
	return parts.join(' + ') + per;
}

/** A method's draft, to send back changed. */
export function methodDraft(m: MethodFigures): PaymentMethodDraft {
	return {
		name: m.name,
		aliases: m.aliases,
		fixed: m.fixed,
		feeBp: m.feeBp,
		chargedPer: m.chargedPer,
		account: m.account,
		plannedBp: m.plannedBp
	};
}

/**
 * Income typed into the Tickets category by hand. The sales don't know it, but it is in the
 * category's balance, so the Tickets page shows it to add up with the rest of the app.
 */
export function otherTicketIncome(snapshot: EventSnapshot): number {
	const category = snapshot.accounts.find((a) => a.role === 'tickets');
	if (!category) return 0;
	return snapshot.txns
		.filter((t) => t.origin.type === 'manual')
		.flatMap((t) => t.lines)
		.filter((l) => l.account === category.id)
		.reduce((sum, l) => sum - l.amount, 0);
}

/** `2,5 %` (De) or `2.5%` (En), without trailing zeros. */
export function formatFee(bp: number, format: NumberFormat): string {
	const text = String(bp / 100);
	return format === 'de' ? `${text.replace('.', ',')} %` : `${text}%`;
}

/** The number in the fee field, without the sign: `2,5` (De) or `2.5` (En). */
export function feeInput(bp: number, format: NumberFormat): string {
	const text = String(bp / 100);
	return format === 'de' ? text.replace('.', ',') : text;
}

/** `2,5`, `2.5`, `2,5 %` or empty (no fee) as basis points; null when it is not a percentage. */
export function parseFee(input: string): number | null {
	const s = input.replace(/\s|%/g, '');
	if (!s) return 0;
	const m = s.match(/^(\d{1,3})(?:[.,](\d{1,2}))?$/);
	if (!m) return null;
	return Number(m[1]) * 100 + Number((m[2] ?? '').padEnd(2, '0'));
}

/** Conflicts per order and tier: the navigation badge. */
export function conflictCount(tickets: Tickets): number {
	return tickets.conflicts.reduce((n, c) => n + c.removed.length, 0);
}

/** A count or quota: digits only. Empty is null; anything else is NaN. */
export function parseCount(input: string): number | null {
	const s = input.trim();
	if (!s) return null;
	return /^\d+$/.test(s) ? Number(s) : NaN;
}

/** `9 Jun`: the short date of an import. */
export function shortDay(iso: string): string {
	return new Date(`${iso}T12:00:00`).toLocaleDateString('en-GB', {
		day: 'numeric',
		month: 'short'
	});
}

export type SalesView = 'tickets' | 'revenue';

/** One column of the sales chart. A segment's `tier` is its index among the tiers. */
export type SalesBar = {
	point: SalesPoint;
	/** Places in tickets, net income in revenue, as written over the column. */
	value: number;
	segments: { tier: number; value: number }[];
	/** Sold but no longer taking a place. Only in tickets. */
	cancelled: number;
	/** The height to scale: the segments and what was cancelled. */
	size: number;
};

/** What the chart draws per point: places by tier under the cancelled, or net income by tier. */
export function salesBars(points: SalesPoint[], view: SalesView): SalesBar[] {
	return points.map((point) => {
		const segments = point.tiers.map((t, tier) => ({
			tier,
			value: view === 'tickets' ? t.places : Math.max(0, t.net)
		}));
		const cancelled = view === 'tickets' ? point.total.sold - point.total.places : 0;
		return {
			point,
			value: view === 'tickets' ? point.total.places : point.total.net,
			segments,
			cancelled,
			size: segments.reduce((n, s) => n + s.value, cancelled)
		};
	});
}

/** The places of all tiers, or null when a tier has no quota and the total means nothing. */
export function totalQuota(tiers: TierFigures[]): number | null {
	if (!tiers.length) return null;
	let total = 0;
	for (const t of tiers) {
		if (t.quota === null) return null;
		total += t.quota;
	}
	return total;
}

/** Which date labels fit: every `step`th, counted from the last, which always shows. */
export function labelStep(count: number, width: number, labelWidth = 48): number {
	return Math.max(1, Math.ceil(count / Math.max(1, Math.floor(width / labelWidth))));
}

/** Hundredths as a number without trailing zeros: `1,5` (De) or `122.46` (En). */
export function formatHundredths(n: number, format: NumberFormat): string {
	const text = String(n / 100);
	return format === 'de' ? text.replace('.', ',') : text;
}

/** `1,5` or `1.5` tickets per order as hundredths; null when it is not a count of at least 1. */
export function parseOrderSize(input: string): number | null {
	const m = input.trim().match(/^(\d{1,4})(?:[.,](\d{1,2}))?$/);
	if (!m) return null;
	const size = Number(m[1]) * 100 + Number((m[2] ?? '').padEnd(2, '0'));
	return size >= 100 ? size : null;
}

// The fee rules below repeat the core's (`payments.rs`) for figures that are only shown while
// something is tried: the planned shares as they are typed, and What if. Every figure that is
// kept comes from the core.

const halfUp = (n: number, d: number) => Math.floor((n * 2 + d) / (d * 2));

/** The fee on one ticket at `price`, as `FeeRate::fee`. A free ticket pays none. */
export const feeOn = (rate: FeeRate, price: Cents) =>
	price > 0 ? rate.fixed + halfUp(price * rate.feeBp, 10000) : 0;

/** The fee on `tickets` hundredths that bring in `gross`, as `FeeRate::on`. */
export const feeOnPlan = (rate: FeeRate, tickets: number, gross: Cents) =>
	halfUp(rate.fixed * tickets * 100 + gross * rate.feeBp, 10000);

/** A method's fee terms, without what a plugin needn't see. */
export type MethodTerms = Pick<PaymentMethod, 'id' | 'fixed' | 'feeBp' | 'chargedPer'>;

/**
 * The expected fee per ticket for a mix, as `expected_rate`: the shop fee plus each method's fee
 * weighted by its share, a fixed fee per order spread over the tickets per order (hundredths).
 */
export function expectedRate(
	methods: MethodTerms[],
	shop: ShopFee,
	shares: Record<number, number>,
	orderSize: number
): FeeRate {
	const weight = (m: MethodTerms) => shares[m.id] ?? 0;
	const total = methods.reduce((n, m) => n + weight(m), 0);
	const size = Math.max(100, orderSize);
	let fixed = 0;
	let bp = 0;
	for (const m of methods) {
		const [num, den] = total === 0 ? [1, methods.length] : [weight(m), total];
		const perTicket =
			m.chargedPer === 'order' ? Math.floor((m.fixed * 100 * 100) / size) : m.fixed * 100;
		fixed += Math.floor((perTicket * num) / den);
		bp += Math.floor((m.feeBp * 100 * num) / den);
	}
	return {
		fixed: Math.floor((fixed + 50) / 100) + shop.fixed,
		feeBp: Math.floor((bp + 50) / 100) + shop.feeBp
	};
}

/** The average price of the tiers that cost something, as the budget plans with; null without. */
export function averagePrice(tiers: TierFigures[]): Cents | null {
	const prices = tiers.map((t) => t.price).filter((p) => p > 0);
	return prices.length
		? halfUp(
				prices.reduce((n, p) => n + p, 0),
				prices.length
			)
		: null;
}

/** One method's fee per ticket at the order size, without the shop fee. */
export const methodRate = (m: MethodTerms, orderSize: number) =>
	expectedRate([m], { fixed: 0, feeBp: 0 }, {}, orderSize);
