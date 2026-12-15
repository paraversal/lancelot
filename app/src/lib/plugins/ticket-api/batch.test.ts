import { describe, expect, it } from 'vitest';

import type { Pulled } from '../api';
import { ticketsOf } from './batch';

const pulled = (fields: string[], rows: Pulled['rows']): Pulled => ({
	label: 'Shop',
	fields,
	sha256: 'abc',
	rows,
	problems: [],
	missing: []
});

describe('The tickets of a pull', () => {
	it('take their payment method from the Payment field, a blank one leaving it to the default', () => {
		const read = ticketsOf(
			pulled(
				['tier', 'order', 'payment'],
				[
					{ tier: 'Regular', order: '1', payment: 'PayPal' },
					{ tier: 'Regular', order: '2' }
				]
			),
			null
		);
		expect('batch' in read && read.batch.tickets).toEqual([
			{ tier: 'Regular', order: '1', method: 'PayPal' },
			{ tier: 'Regular', order: '2', method: null }
		]);
	});

	it('say nothing of the method when the source has no Payment field', () => {
		const read = ticketsOf(pulled(['tier'], [{ tier: 'Regular' }]), null);
		expect('batch' in read && read.batch.tickets).toEqual([{ tier: 'Regular', order: null }]);
	});
});
