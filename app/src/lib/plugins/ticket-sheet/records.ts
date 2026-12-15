// What the plugin keeps in the event file: the sheet's column names, and whether its rows have
// an order ID. A template copies them. And what a sheet means: one ticket per row, and a row it
// can't use is listed (R-TKT-4). The payment column is optional: unset, or empty in a row, the
// ticket is paid the event's default way.
import type { BatchTicket } from '../../api/generated/BatchTicket';
import type { PluginChange, PluginRecord, Table, TicketBatch } from '../api';

/**
 * `orderIds` off, only the tier column is read: conflicts are then found per tier (R-TKT-12).
 * The order column's name is kept for when it is switched back on. An empty `payment` reads no
 * payment column.
 */
export type TicketColumns = { tier: string; order: string; orderIds: boolean; payment: string };

export type Problem = 'noTier' | 'noOrder' | 'cellError';

export type Sheet = { batch: TicketBatch; problems: { row: number; problem: Problem }[] };

export const SHEET_EXTENSIONS = ['ods', 'xlsx', 'csv'];

export const isSheet = (path: string) =>
	SHEET_EXTENSIONS.includes(path.split('.').pop()?.toLowerCase() ?? '');

const DEFAULT_COLUMNS: TicketColumns = {
	tier: 'Ticket',
	order: 'Order ID',
	orderIds: true,
	payment: ''
};

/**
 * The columns the sheet is read from (R-TKT-3). A record that doesn't fit is ignored and kept; one
 * written before sheets could do without order IDs has them. Once the event has imports, `locked`
 * says whether they have order IDs, and the sheet is read the same way.
 */
export function columnsOf(records: PluginRecord[], locked: boolean | null = null): TicketColumns {
	const v = records.find((r) => r.key === 'columns')?.value as Partial<TicketColumns> | null;
	const columns =
		typeof v?.tier === 'string' && typeof v?.order === 'string'
			? {
					tier: v.tier,
					order: v.order,
					orderIds: v.orderIds !== false,
					payment: typeof v.payment === 'string' ? v.payment : ''
				}
			: DEFAULT_COLUMNS;
	return { ...columns, orderIds: locked ?? columns.orderIds };
}

/** The names of the columns to read: the tier, then the order and the payment if read. */
export const columnsRead = ({ tier, order, orderIds, payment }: TicketColumns) => [
	tier,
	...(orderIds ? [order] : []),
	...(payment.trim() ? [payment] : [])
];

/** What is wrong with these names, or null. Columns are matched ignoring case. */
export function columnsError({ tier, order, orderIds, payment }: TicketColumns): string | null {
	if (!tier.trim()) return orderIds ? 'enter both column names' : 'enter the tier column';
	if (orderIds && !order.trim()) return 'enter both column names';
	const same = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase();
	if (orderIds && same(tier, order)) return 'tier and order need different columns';
	if (payment.trim() && (same(payment, tier) || (orderIds && same(payment, order)))) {
		return 'payment needs a column of its own';
	}
	return null;
}

/** A table read with [`columnsRead`] for `columns`. */
export function sheetOf(table: Table, columns: TicketColumns = DEFAULT_COLUMNS): Sheet {
	const tickets: BatchTicket[] = [];
	const problems: Sheet['problems'] = table.errors.map((row) => ({ row, problem: 'cellError' }));
	const reads = !!columns.payment.trim();
	for (const { row, cells } of table.rows) {
		const [tier, ...rest] = cells;
		const order = columns.orderIds ? (rest.shift() ?? null) : null;
		const method = reads ? rest.shift() || null : null;
		if (!tier) problems.push({ row, problem: 'noTier' });
		else if (columns.orderIds && !order) problems.push({ row, problem: 'noOrder' });
		else tickets.push(reads ? { tier, order, method } : { tier, order });
	}
	problems.sort((a, b) => a.row - b.row);
	return { batch: { source: table.source, sha256: table.sha256, tickets }, problems };
}

export const setColumns = ({ tier, order, orderIds, payment }: TicketColumns): PluginChange => ({
	key: 'columns',
	scope: 'setup',
	value: { tier: tier.trim(), order: order.trim(), orderIds, payment: payment.trim() }
});
