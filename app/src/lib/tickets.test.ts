import { describe, expect, it } from 'vitest';

import example from './api/fixtures/example-event.json';
import type { EventSnapshot } from './api/generated/EventSnapshot';
import type { SalesPoint } from './api/generated/SalesPoint';
import type { TierFigures } from './api/generated/TierFigures';
import type { Tickets } from './api/generated/Tickets';
import {
	conflictCount,
	expectedRate,
	feeInput,
	feeOn,
	feeOnPlan,
	formatHundredths,
	formatFee,
	labelStep,
	methodFee,
	otherTicketIncome,
	parseCount,
	parseFee,
	parseOrderSize,
	salesBars,
	totalQuota
} from './tickets';

describe('other ticket income', () => {
	const snapshot = example as unknown as EventSnapshot;
	const category = snapshot.accounts.find((a) => a.role === 'tickets')!;

	it('adds up what was typed into the category', () => {
		expect(otherTicketIncome(snapshot)).toBe(652750);
	});

	it('leaves out generated income', () => {
		const txns = snapshot.txns.map((t) =>
			t.lines.some((l) => l.account === category.id)
				? { ...t, origin: { type: 'ticketImport' as const, method: 1 } }
				: t
		);
		expect(otherTicketIncome({ ...snapshot, txns })).toBe(0);
	});

	it('takes off a correction typed as a negative amount', () => {
		const correction = {
			...snapshot.txns[0],
			origin: { type: 'manual' as const },
			lines: [{ account: category.id, amount: 5000, budgetLine: null, costCentre: null }]
		};
		const txns = [...snapshot.txns, correction];
		expect(otherTicketIncome({ ...snapshot, txns })).toBe(647750);
	});
});

describe('conflicts', () => {
	it('count per order and tier', () => {
		const removed = (tier: number) => ({ tier, count: 2, since: 1, matches: [] });
		const tickets = {
			conflicts: [
				{ order: '1', removed: [removed(1), removed(2)], added: [] },
				{ order: '2', removed: [removed(1)], added: [] }
			]
		} as unknown as Tickets;
		expect(conflictCount(tickets)).toBe(3);
	});
});

describe('fees', () => {
	it('read a percentage in either format as basis points', () => {
		expect(parseFee('2,5')).toBe(250);
		expect(parseFee('2.5 %')).toBe(250);
		expect(parseFee('0,25')).toBe(25);
		expect(parseFee('10')).toBe(1000);
		expect(parseFee('')).toBe(0);
		expect(parseFee('2,555')).toBeNull();
		expect(parseFee('-1')).toBeNull();
		expect(parseFee('1.000')).toBeNull();
	});

	it('show without trailing zeros', () => {
		expect(formatFee(250, 'de')).toBe('2,5 %');
		expect(formatFee(250, 'en')).toBe('2.5%');
		expect(formatFee(0, 'de')).toBe('0 %');
		expect(feeInput(1025, 'de')).toBe('10,25');
	});
});

describe('parseCount', () => {
	it('takes digits only', () => {
		expect(parseCount(' 12 ')).toBe(12);
		expect(parseCount('')).toBeNull();
		expect(parseCount('1,5')).toBeNaN();
	});
});

describe('sales chart', () => {
	const figures = (sold: number, places: number, net: number) => ({
		sheet: sold,
		cancelled: sold - places,
		manual: 0,
		sold,
		places,
		unresolved: 0,
		gross: net,
		fees: 0,
		refunds: 0,
		net
	});
	const point = {
		date: '2026-06-09',
		import: 1,
		tiers: [
			{ tier: 1, ...figures(10, 8, 25000) },
			{ tier: 2, ...figures(5, 5, -80) }
		],
		total: figures(15, 13, 24920)
	} as SalesPoint;

	it('stacks places by tier under what was cancelled', () => {
		const [bar] = salesBars([point], 'tickets');
		expect(bar.value).toBe(13);
		expect(bar.segments.map((s) => s.value)).toEqual([8, 5]);
		expect(bar.cancelled).toBe(2);
		expect(bar.size).toBe(15);
	});

	it('stacks net income by tier and draws nothing below zero', () => {
		const [bar] = salesBars([point], 'revenue');
		expect(bar.value).toBe(24920);
		expect(bar.segments.map((s) => s.value)).toEqual([25000, 0]);
		expect(bar.cancelled).toBe(0);
		expect(bar.size).toBe(25000);
	});

	it('has a quota line only when every tier has a quota', () => {
		const tier = (quota: number | null) => ({ quota }) as TierFigures;
		expect(totalQuota([tier(60), tier(200)])).toBe(260);
		expect(totalQuota([tier(60), tier(null)])).toBeNull();
		expect(totalQuota([])).toBeNull();
	});

	it('thins the date labels when they do not fit', () => {
		expect(labelStep(6, 355)).toBe(1);
		expect(labelStep(30, 355)).toBe(5);
		expect(labelStep(1, 10)).toBe(1);
	});
});

describe("a payment method's fee", () => {
	// The amount has a non-breaking space before the euro sign.
	const plain = (text: string) => text.replace(/\s/g, ' ');

	it('names the fixed part, the percentage and what the fixed part is charged on', () => {
		const fee = { fixed: 39, feeBp: 299, chargedPer: 'order' as const };
		expect(plain(methodFee(fee, 'de'))).toBe('0,39 € + 2,99 % per order');
		expect(plain(methodFee({ ...fee, chargedPer: 'ticket' }, 'de'))).toBe(
			'0,39 € + 2,99 % per ticket'
		);
	});

	it('is charged per ticket when there is no fixed part, and none at all says so', () => {
		expect(plain(methodFee({ fixed: 0, feeBp: 250, chargedPer: 'order' }, 'en'))).toBe(
			'2.5% per ticket'
		);
		expect(plain(methodFee({ fixed: 0, feeBp: 0, chargedPer: 'order' }, 'en'))).toBe('No fee');
	});

	it('leaves out what it is charged on when it is not given', () => {
		expect(plain(methodFee({ fixed: 0, feeBp: 200 }, 'de'))).toBe('2 %');
	});
});

describe('fees as the core works them out', () => {
	const paypal = { id: 1, fixed: 39, feeBp: 299, chargedPer: 'order' as const };
	const transfer = { id: 2, fixed: 0, feeBp: 0, chargedPer: 'order' as const };
	const noShop = { fixed: 0, feeBp: 0 };

	it('weights the methods by their shares and spreads a fixed fee over the order', () => {
		// The same figures as payments.rs.
		const planned = { 1: 7000, 2: 3000 };
		expect(expectedRate([paypal, transfer], noShop, planned, 200)).toEqual({
			fixed: 14,
			feeBp: 209
		});
		expect(expectedRate([paypal, transfer], noShop, planned, 100).fixed).toBe(27);
		expect(expectedRate([paypal, transfer], noShop, { 1: 3333, 2: 6667 }, 150)).toEqual({
			fixed: 9,
			feeBp: 100
		});
		// No shares: the methods count equally. The shop fee comes on top.
		expect(expectedRate([paypal, transfer], { fixed: 10, feeBp: 50 }, {}, 100)).toEqual({
			fixed: 30,
			feeBp: 200
		});
	});

	it('rounds a fee half-up, once for many tickets', () => {
		expect(feeOn({ fixed: 0, feeBp: 250 }, 2500)).toBe(63);
		expect(feeOn({ fixed: 40, feeBp: 250 }, 0)).toBe(0);
		expect(feeOnPlan({ fixed: 20, feeBp: 299 }, 250, 3750)).toBe(162);
	});

	it('reads and writes tickets per order', () => {
		expect(parseOrderSize('1,5')).toBe(150);
		expect(parseOrderSize('2')).toBe(200);
		expect(parseOrderSize('0,5')).toBeNull();
		expect(parseOrderSize('x')).toBeNull();
		expect(formatHundredths(150, 'de')).toBe('1,5');
		expect(formatHundredths(12246, 'en')).toBe('122.46');
	});
});
