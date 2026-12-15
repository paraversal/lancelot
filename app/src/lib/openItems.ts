// What an open item says, in words, on the Overview, in the close panel and in the report.
import type { EventSnapshot } from './api/generated/EventSnapshot';
import type { NumberFormat } from './api/generated/NumberFormat';
import type { OpenItem } from './api/generated/OpenItem';
import { differenceText, formatDate } from './format';
import { dueText } from './invoices';

export interface ItemText {
	text: string;
	amount: number | null;
}

export function describe(item: OpenItem, snapshot: EventSnapshot, format: NumberFormat): ItemText {
	const name = (id: number) => snapshot.accounts.find((a) => a.id === id)?.name ?? '';
	switch (item.type) {
		case 'personBalance':
			return {
				text: `${name(item.person)} ${item.net > 0 ? 'is owed' : 'owes'}`,
				amount: Math.abs(item.net)
			};
		case 'missingReceipt': {
			const txn = snapshot.txns.find((t) => t.id === item.txn);
			return { text: `No receipt: ${txn?.description || 'entry'}`, amount: txn?.amount ?? null };
		}
		case 'closingCountMissing':
			return { text: `${name(item.account)} not counted`, amount: null };
		case 'cashDifference':
			return {
				text: `${name(item.account)}: ${differenceText(item.difference, format)}`,
				amount: null
			};
		case 'reconciliationMismatch': {
			const date = snapshot.reconciliations.find((r) => r.id === item.checkpoint)?.date;
			const on = date ? `, ${formatDate(date, format)}` : '';
			return {
				text: `${name(item.account)}${on}: ${differenceText(item.difference, format)}`,
				amount: null
			};
		}
		case 'unpaidInvoice': {
			const txn = snapshot.txns.find((t) => t.id === item.txn);
			const what = txn?.description || 'invoice';
			const due = dueText(txn?.due ?? null, format);
			const when = due?.overdue ? `, ${due.text}` : '';
			return { text: `Unpaid: ${what}, ${name(item.supplier)}${when}`, amount: item.open };
		}
		case 'supplierCredit':
			return { text: `${name(item.supplier)} owes`, amount: Math.abs(item.net) };
		case 'ticketConflicts':
			return {
				text: `${item.count} ticket ${item.count === 1 ? 'conflict' : 'conflicts'}`,
				amount: null
			};
	}
}
