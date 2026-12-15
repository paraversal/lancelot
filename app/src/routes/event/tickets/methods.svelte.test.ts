import { fireEvent, render, screen, within } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { api } from '#lib/api/index.ts';
import example from '#lib/api/fixtures/example-event.json';
import type { EventSnapshot } from '#lib/api/generated/EventSnapshot.ts';
import type { MethodFigures } from '#lib/api/generated/MethodFigures.ts';
import { session } from '#lib/state/session.svelte.ts';
import Page from './+page.svelte';
import type { ImportPreview } from '#lib/api/generated/ImportPreview.ts';
import CancellationPanel from './CancellationPanel.svelte';
import ImportPanel from './ImportPanel.svelte';
import MethodPanel from './MethodPanel.svelte';
import MixPanel from './MixPanel.svelte';
import TierPanel from './TierPanel.svelte';
import SalePanel from './SalePanel.svelte';
import ShopFeePanel from './ShopFeePanel.svelte';

vi.mock('$app/navigation', () => ({ goto: vi.fn() }));

const snapshot = example as unknown as EventSnapshot;

const method = (m: Partial<MethodFigures> & { id: number; name: string }): MethodFigures => ({
	aliases: [],
	fixed: 0,
	feeBp: 0,
	chargedPer: 'order',
	account: 1,
	plannedBp: 0,
	tickets: 0,
	gross: 0,
	fees: 0,
	...m
});

/** Bank (1) takes the default method's money, the cash box (2) PayPal's. */
function open(change: (s: EventSnapshot) => void = () => {}) {
	const next = structuredClone(snapshot);
	next.tickets.methods = [
		method({ id: 1, name: 'Default' }),
		method({
			id: 2,
			name: 'PayPal',
			aliases: ['PP'],
			fixed: 39,
			feeBp: 299,
			account: 2,
			tickets: 3,
			gross: 4500,
			fees: 252
		})
	];
	next.tickets.tiers = [
		{
			id: 1,
			name: 'Regular',
			price: 1500,
			quota: null,
			aliases: [],
			sold: 3,
			places: 3,
			sheet: 3,
			manual: 0,
			cancelled: 0,
			gross: 4500,
			fees: 252,
			refunds: 0,
			net: 4248,
			unresolved: 0
		}
	];
	next.tickets.paidWith = [{ order: 'A1', tier: 1, method: 2 }];
	change(next);
	session.update({
		revision: Date.now(),
		path: '/x.lancelot',
		fileName: 'x.lancelot',
		snapshot: next,
		integrity: { issues: [] },
		backupError: null
	});
}

/** Each command answers with the event as it is. */
const unchanged = () => Promise.resolve(session.event!);
const settled = () => new Promise((resolve) => setTimeout(resolve));
const save = () => fireEvent.click(screen.getByRole('button', { name: /^Save/ }));

afterEach(() => vi.restoreAllMocks());

describe('The payment methods on the Tickets page', () => {
	it('lists each method with its fee and what it cost, the default marked, and the shop fee', () => {
		open();
		render(Page);
		const list = screen.getByLabelText('Payment methods');
		const rows = within(list).getAllByRole('button');
		expect(rows.map((r) => r.textContent?.replace(/\s+/g, ' ').trim())).toEqual([
			'Default default No fee –',
			// 0,84 € of a 15 € ticket, one ticket per order.
			'PayPal 0,39 € + 2,99 % per order 5,6 % at 15,00 € −2,52 €',
			'Payment method',
			'Shop fee None',
			'Expected fee No fee per ticket · as planned'
		]);
	});

	it('opens a method in the panel', async () => {
		open();
		render(Page);
		await fireEvent.click(screen.getByRole('button', { name: /^PayPal/ }));
		expect(screen.getByRole('heading', { name: 'PayPal' })).toBeTruthy();
		expect(screen.getByText('in use · cannot delete')).toBeTruthy();
	});
});

describe('The payment method panel', () => {
	it('adds a method with its fee, account and other names', async () => {
		open();
		const add = vi.spyOn(api, 'addPaymentMethod').mockImplementation(unchanged);
		const setDefault = vi.spyOn(api, 'setDefaultMethod').mockImplementation(unchanged);
		render(MethodPanel, { id: null, onclose: () => {} });
		await fireEvent.input(screen.getByLabelText('Name'), { target: { value: 'Card' } });
		await fireEvent.input(screen.getByLabelText('Percentage'), { target: { value: '1,5' } });
		await fireEvent.click(screen.getByRole('radio', { name: 'Per ticket' }));
		await fireEvent.input(screen.getByLabelText('Another name in the sheet'), {
			target: { value: 'Kreditkarte' }
		});
		await save();
		await settled();
		expect(add.mock.calls[0][0]).toEqual({
			name: 'Card',
			aliases: ['Kreditkarte'],
			fixed: 0,
			feeBp: 150,
			chargedPer: 'ticket',
			// Where the default's money arrives.
			account: 1,
			plannedBp: 0
		});
		expect(setDefault).not.toHaveBeenCalled();
	});

	it('changes a method and makes it the default', async () => {
		open();
		const update = vi.spyOn(api, 'updatePaymentMethod').mockImplementation(unchanged);
		const setDefault = vi.spyOn(api, 'setDefaultMethod').mockImplementation(unchanged);
		render(MethodPanel, { id: 2, onclose: () => {} });
		await fireEvent.change(screen.getByLabelText('Money arrives in'), { target: { value: '0' } });
		await fireEvent.click(screen.getByRole('checkbox', { name: /^Default/ }));
		await save();
		await settled();
		expect(update.mock.calls[0]).toEqual([
			2,
			expect.objectContaining({
				name: 'PayPal',
				aliases: ['PP'],
				fixed: 39,
				feeBp: 299,
				account: null
			})
		]);
		expect(setDefault).toHaveBeenCalledWith(2);
	});

	it('cannot delete the default, nor a method something was paid with', () => {
		open();
		const { unmount } = render(MethodPanel, { id: 1, onclose: () => {} });
		expect(screen.getByText('default · cannot delete')).toBeTruthy();
		expect(screen.queryByRole('button', { name: 'Delete' })).toBeNull();
		unmount();
		render(MethodPanel, { id: 2, onclose: () => {} });
		expect(screen.getByText('in use · cannot delete')).toBeTruthy();
	});

	it('deletes an unused method', async () => {
		open((s) => {
			s.tickets.methods[1].tickets = 0;
			s.tickets.paidWith = [];
		});
		const remove = vi.spyOn(api, 'deletePaymentMethod').mockImplementation(unchanged);
		render(MethodPanel, { id: 2, onclose: () => {} });
		await fireEvent.click(screen.getByRole('button', { name: 'Delete' }));
		await fireEvent.click(screen.getByRole('button', { name: 'Delete' }));
		expect(remove).toHaveBeenCalledWith(2);
	});

	it('refuses a percentage it cannot read', async () => {
		open();
		const update = vi.spyOn(api, 'updatePaymentMethod').mockImplementation(unchanged);
		render(MethodPanel, { id: 2, onclose: () => {} });
		await fireEvent.input(screen.getByLabelText('Percentage'), { target: { value: 'lots' } });
		await save();
		await settled();
		expect(update).not.toHaveBeenCalled();
		expect(screen.getByText('enter a percentage, such as 2,99')).toBeTruthy();
	});
});

describe('The shop fee panel', () => {
	it('saves the fixed part and the percentage', async () => {
		open();
		const set = vi.spyOn(api, 'setShopFee').mockImplementation(unchanged);
		render(ShopFeePanel, { onclose: () => {} });
		await fireEvent.input(screen.getByLabelText('Percentage'), { target: { value: '2' } });
		await save();
		await settled();
		expect(set).toHaveBeenCalledWith({ fixed: 0, feeBp: 200 });
	});
});

describe('The expected fee', () => {
	const text = (id: string) => screen.getByTestId(id).textContent?.replace(/\s+/g, ' ').trim();

	it('is planned from the shares of the methods and the tickets per order', async () => {
		open();
		const update = vi.spyOn(api, 'updatePaymentMethod').mockImplementation(unchanged);
		const size = vi.spyOn(api, 'setPlannedOrderSize').mockImplementation(unchanged);
		render(MixPanel, { onclose: () => {} });
		await fireEvent.input(screen.getByLabelText('PayPal'), { target: { value: '70' } });
		await fireEvent.input(screen.getByLabelText('Default'), { target: { value: '30' } });
		await fireEvent.input(screen.getByLabelText('Tickets per order'), {
			target: { value: '1,5' }
		});
		// 70 % × 0,39 € ÷ 1,5 = 0,18 €; 70 % × 2,99 % = 2,09 %. On 15 €: 0,49 €.
		expect(text('mix-preview')).toBe('Expected: 0,18 € + 2,09 % per ticket, 0,49 € at 15,00 €.');
		await save();
		await settled();
		expect(update).toHaveBeenCalledWith(1, expect.objectContaining({ plannedBp: 3000 }));
		expect(update).toHaveBeenCalledWith(2, expect.objectContaining({ plannedBp: 7000 }));
		expect(size).toHaveBeenCalledWith(150);
	});

	it('counts every ticket as a payment without order IDs, and follows what sold', () => {
		open((s) => {
			s.tickets.orderIds = false;
			s.tickets.feeMix = {
				shares: [
					{ method: 1, shareBp: 2500 },
					{ method: 2, shareBp: 7500 }
				],
				orderSize: 100,
				actual: true
			};
		});
		render(MixPanel, { onclose: () => {} });
		expect(screen.queryByLabelText('Tickets per order')).toBeNull();
		expect(
			screen.getByText('The sheet has no order IDs, so every ticket is booked as its own payment.')
		).toBeTruthy();
		expect(text('actual-mix')).toContain('follows what sold: 25 % Default, 75 % PayPal.');
	});

	it('shows on a tier in all and per method', async () => {
		open((s) => (s.tickets.expectedFee = { fixed: 39, feeBp: 299 }));
		render(TierPanel, { id: 1, onclose: () => {} });
		const rows = [
			...screen.getByRole('group', { name: 'Per ticket' }).querySelectorAll('.line')
		].map((r) => r.textContent?.replace(/\s+/g, ' ').trim());
		expect(rows).toEqual([
			'Expected fee per ticket−0,84 €',
			'Paid with Default–',
			'Paid with PayPal−0,84 €',
			'Net per ticket14,16 €'
		]);
	});
});

describe('A manual sale', () => {
	it('is paid the default way unless another method is chosen', async () => {
		// An earlier sale paid the default way: a new one takes its recipient and its method.
		open((s) => {
			s.tickets.manualSales = [
				{
					id: 1,
					tier: 1,
					count: 1,
					destination: 2,
					date: '2026-06-13',
					reference: null,
					method: 1,
					gross: 1500,
					fees: 0,
					txn: null
				}
			];
		});
		const add = vi.spyOn(api, 'addManualSale').mockImplementation(unchanged);
		render(SalePanel, { id: null, onopen: () => {}, onclose: () => {} });
		const paid = screen.getByLabelText('Paid with') as HTMLSelectElement;
		expect(paid.value).toBe('1');
		await fireEvent.change(paid, { target: { value: '2' } });
		expect(screen.getByText('Fee 0,39 € + 2,99 % on the sale')).toBeTruthy();
		await fireEvent.input(screen.getByLabelText('Count'), { target: { value: '2' } });
		await save();
		await settled();
		expect(add.mock.calls[0][0]).toEqual(expect.objectContaining({ count: 2, method: 2 }));
	});
});

describe('A cancellation of an order', () => {
	it('is refunded from the account of the method the order was paid with', async () => {
		open();
		render(CancellationPanel, { id: null, onclose: () => {} });
		const from = screen.getByLabelText('From') as HTMLSelectElement;
		// No order yet: the default method's account.
		expect(from.value).toBe('1');
		await fireEvent.input(screen.getByLabelText('Order ID'), { target: { value: 'A1' } });
		expect(from.value).toBe('2');
	});
});

describe('The import review', () => {
	const preview = (change: Partial<ImportPreview> = {}): ImportPreview => ({
		filename: 'sheet.csv',
		sha256: 'abcdef0123',
		sameFile: false,
		previous: null,
		current: true,
		tickets: 5,
		unknown: [],
		unknownMethods: [],
		mixedMethods: [],
		methods: [
			{ method: 1, count: 2 },
			{ method: 2, count: 3 }
		],
		defaulted: 1,
		orderIdsDiffer: false,
		tiers: [],
		removed: [],
		receiptsLost: [],
		...change
	});
	const review = (onnewmethod = vi.fn()) => {
		render(ImportPanel, {
			batch: { source: 'sheet.csv', sha256: 'abcdef0123', tickets: [] },
			onclose: () => {},
			onnewtier: () => {},
			onnewmethod
		});
		return onnewmethod;
	};
	const importButton = () => screen.getByRole('button', { name: /^Import/ }) as HTMLButtonElement;

	it('shows the tickets per method and those the sheet named no method for', async () => {
		open();
		vi.spyOn(api, 'previewTickets').mockResolvedValue(preview());
		review();
		await settled();
		const paid = [...screen.getByLabelText('Paid with').children].map((c) =>
			c.textContent?.replace(/\s+/g, ' ').trim()
		);
		expect(paid).toEqual([
			'Default 2',
			'PayPal 3',
			'1 ticket names no payment method: paid the default way'
		]);
		expect(importButton().disabled).toBe(false);
	});

	it('maps a payment value to a method as another name of it, or makes a new method', async () => {
		open();
		vi.spyOn(api, 'previewTickets').mockResolvedValue(
			preview({ unknownMethods: [{ name: 'Kreditkarte', rows: 2 }] })
		);
		const update = vi.spyOn(api, 'updatePaymentMethod').mockImplementation(unchanged);
		const onnewmethod = review();
		await settled();
		expect(importButton().disabled).toBe(true);
		expect(screen.getByText('1 payment method to map')).toBeTruthy();

		await fireEvent.change(screen.getByLabelText('Payment method it names'), {
			target: { value: '2' }
		});
		await settled();
		expect(update.mock.calls[0]).toEqual([
			2,
			expect.objectContaining({ name: 'PayPal', aliases: ['PP', 'Kreditkarte'] })
		]);

		await fireEvent.click(screen.getByRole('button', { name: /New method/ }));
		expect(onnewmethod).toHaveBeenCalledWith('Kreditkarte', expect.anything());
	});
});
