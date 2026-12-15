import { describe, expect, it } from 'vitest';

import type { EventSnapshot } from './api/generated/EventSnapshot';
import type { OpenInvoice } from './api/generated/OpenInvoice';
import { dueText, unpaid } from './invoices';

const invoice = (open: number, due: string | null): OpenInvoice => ({
	txn: 1,
	supplier: 2,
	date: '2026-06-01',
	due,
	amount: open,
	open
});

describe('dueText', () => {
	it('says when an invoice is due, and when it is overdue', () => {
		expect(dueText(null, 'de', '2026-06-20')).toBeNull();
		expect(dueText('2026-06-24', 'de', '2026-06-20')).toEqual({
			text: 'due 24.06.2026',
			overdue: false
		});
		expect(dueText('2026-06-20', 'en', '2026-06-20')?.overdue).toBe(false);
		expect(dueText('2026-06-19', 'en', '2026-06-20')).toEqual({
			text: 'overdue since 2026-06-19',
			overdue: true
		});
	});
});

describe('unpaid', () => {
	it('counts the open invoices, what is open of them and how many are overdue', () => {
		const snapshot = {
			openInvoices: [
				invoice(30_000, '2026-06-10'),
				invoice(15_000, '2026-07-01'),
				invoice(500, null)
			]
		} as EventSnapshot;
		expect(unpaid(snapshot, '2026-06-20')).toEqual({ count: 3, total: 45_500, overdue: 1 });
	});
});
