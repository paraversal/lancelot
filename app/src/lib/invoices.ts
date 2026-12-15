// Unpaid invoices from suppliers: when each is due, and the notice the Overview shows. The core
// works out what is open; only "overdue" depends on today, which the core does not know.
import type { EventSnapshot } from './api/generated/EventSnapshot';
import type { NumberFormat } from './api/generated/NumberFormat';
import { formatDate, todayISO } from './format';

export interface DueText {
	text: string;
	overdue: boolean;
}

/** `due 24.06.2026`, or `overdue since 24.06.2026` once the date has passed. */
export function dueText(
	due: string | null,
	format: NumberFormat,
	today = todayISO()
): DueText | null {
	if (!due) return null;
	const overdue = due < today;
	return { text: `${overdue ? 'overdue since' : 'due'} ${formatDate(due, format)}`, overdue };
}

export interface Unpaid {
	count: number;
	/** What is still open of them, in cents. */
	total: number;
	overdue: number;
}

/** The unpaid invoices of an event, for the notice on the Overview. */
export function unpaid(snapshot: EventSnapshot, today = todayISO()): Unpaid {
	const open = snapshot.openInvoices;
	return {
		count: open.length,
		total: open.reduce((sum, i) => sum + i.open, 0),
		overdue: open.filter((i) => i.due !== null && i.due < today).length
	};
}
