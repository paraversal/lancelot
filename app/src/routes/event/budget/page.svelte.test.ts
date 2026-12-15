import { fireEvent, render, screen, within } from '@testing-library/svelte';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { api } from '#lib/api/index.ts';
import example from '#lib/api/fixtures/example-event.json';
import type { EventSnapshot } from '#lib/api/generated/EventSnapshot.ts';
import { furthestFromPlan, isOver, isWaiting } from '#lib/budget.ts';
import { session } from '#lib/state/session.svelte.ts';
import Page from './+page.svelte';
import BudgetLinePanel from './BudgetLinePanel.svelte';

vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
vi.mock('$app/state', () => ({ page: { url: new URL('http://x/event/budget') } }));

const snapshot = example as unknown as EventSnapshot;

function open(change: (s: EventSnapshot) => void = () => {}) {
	const copy = structuredClone(snapshot);
	change(copy);
	session.update({
		revision: Date.now(),
		path: '/x.lancelot',
		fileName: 'x.lancelot',
		snapshot: copy,
		integrity: { issues: [] },
		backupError: null
	});
	render(Page);
}

const noFigures = { estimate: 0, actual: 0, forecast: 0 };

beforeEach(() => vi.clearAllMocks());

describe('The Budget page', () => {
	it('heads the table with the sections and the result', () => {
		open();
		const table = screen.getByRole('table', { name: 'Budget' });
		for (const name of ['Income', 'Expenses', 'Result']) {
			expect(within(table).getByRole('rowgroup', { name })).toBeTruthy();
		}
		expect(screen.getByText('Forecast', { selector: '.form-label' })).toBeTruthy();
	});

	it('shows the plan on top while nothing is booked', () => {
		open((s) => {
			s.budget.income = { ...s.budget.income, actual: 0 };
			s.budget.expense = { ...s.budget.expense, actual: 0 };
		});
		expect(screen.queryByText('Forecast', { selector: '.form-label' })).toBeNull();
		expect(screen.getByText('Planned', { selector: '.form-label' })).toBeTruthy();
	});

	it('leads with the result once the event is closed', () => {
		open((s) => {
			s.event.closedAt = '2026-06-20T12:00:00Z';
		});
		expect(screen.getByText('Result', { selector: '.form-label' })).toBeTruthy();
		expect(screen.queryByText('Forecast', { selector: '.form-label' })).toBeNull();
		expect(screen.queryByText('Furthest from plan')).toBeNull();
	});

	it('offers to copy from another event while it has nothing to show', () => {
		open((s) => {
			s.budgetLines = [];
			s.budget.lines = [];
			s.budget.costCentres = [];
			s.budget.categories = s.budget.categories.map((c) => ({ ...c, ...noFigures, unbudgeted: 0 }));
		});
		expect(screen.getByRole('button', { name: 'Copy from another event' })).toBeTruthy();
		expect(screen.queryByRole('rowgroup')).toBeNull();
	});

	it('opens a line from a category with that category chosen', async () => {
		open();
		const category = snapshot.accounts.find(
			(a) => a.kind === 'expense' && snapshot.budgetLines.some((b) => b.category === a.id)
		)!;
		await fireEvent.click(
			screen.getByRole('button', { name: `New budget line in ${category.name}` })
		);
		expect(screen.getByText('New budget line')).toBeTruthy();
		expect((screen.getByLabelText('Category') as HTMLInputElement).value).toBe(category.name);
	});
});

describe('Fees on ticket income', () => {
	/** PayPal's 0,39 € + 2,99 %, and a ticket fees category (99) with the fee line (98). */
	const withFees = (line: boolean) => (s: EventSnapshot) => {
		s.tickets.expectedFee = { fixed: 39, feeBp: 299 };
		s.accounts.push({
			...s.accounts.find((a) => a.kind === 'expense')!,
			id: 99,
			name: 'Ticket fees',
			role: 'ticket_fees'
		});
		if (!line) return;
		s.budgetLines.push({
			id: 98,
			category: 99,
			description: 'Fees on ticket income',
			estimate: { type: 'ticketFees' },
			complete: false,
			costCentre: null
		});
		s.budget.lines.push({ line: 98, estimate: 17204, actual: 0, forecast: 0, fromPlan: 0 });
		s.budget.categories.push({
			category: 99,
			estimate: 17204,
			actual: 0,
			forecast: 0,
			unbudgeted: 0
		});
	};

	it('are offered while ticket income is planned without them', async () => {
		open(withFees(false));
		// 260 tickets bring in 6.500 €: 260 × 0,39 € + 2,99 % = 101,40 € + 194,35 €.
		expect(
			screen.getByText(/The ticket income lines plan 260 tickets/).textContent?.replace(/\s+/g, ' ')
		).toContain('295,75 €');
		const plan = vi.spyOn(api, 'planTicketFees').mockResolvedValue(session.event!);
		await fireEvent.click(screen.getByRole('button', { name: 'Plan fees on ticket income' }));
		expect(plan).toHaveBeenCalled();
	});

	it('show on their line as the fee per ticket, and are not offered twice', () => {
		open(withFees(true));
		expect(screen.queryByRole('button', { name: 'Plan fees on ticket income' })).toBeNull();
		const formulas = [...document.querySelectorAll('.formula')].map((f) =>
			f.textContent?.replace(/\s+/g, ' ')
		);
		expect(formulas).toContain('0,39 € + 2,99 % per ticket');
	});

	it('are an estimate of the ticket fees category, worked out from the income lines', async () => {
		open(withFees(true));
		const line = session.event!.snapshot.budgetLines.find((b) => b.id === 98)!;
		render(BudgetLinePanel, { line, category: null, onclose: () => {} });
		expect(
			screen.getByRole('radio', { name: 'Fees on ticket income' }).getAttribute('aria-checked')
		).toBe('true');
		expect(screen.getByTestId('ticket-fees-basis').textContent?.replace(/\s+/g, ' ')).toContain(
			'260 tickets planned as ticket income, 6.500,00 €, at an expected 0,39 € + 2,99 % each'
		);
		const update = vi.spyOn(api, 'updateBudgetLine').mockResolvedValue(session.event!);
		await fireEvent.click(screen.getAllByRole('button', { name: /^Save/ }).at(-1)!);
		await new Promise((r) => setTimeout(r));
		expect(update).toHaveBeenCalledWith(
			98,
			expect.objectContaining({ estimate: { type: 'ticketFees' } })
		);
	});

	it('are no estimate for other categories', () => {
		open(withFees(false));
		const line = session.event!.snapshot.budgetLines.find((b) => b.description === 'Hall rent')!;
		render(BudgetLinePanel, { line, category: null, onclose: () => {} });
		expect(screen.queryByRole('radio', { name: 'Fees on ticket income' })).toBeNull();
	});
});

describe('Reading the figures', () => {
	const line = (id: number, fromPlan: number) => ({ line: id, fromPlan, ...noFigures });

	it('finds the lines furthest from plan in either direction', () => {
		const lines = [line(1, -100), line(2, 0), line(3, 300), line(4, -200), line(5, 50)];
		expect(furthestFromPlan(lines).map((l) => l.line)).toEqual([3, 4, 1]);
	});

	it('calls an expense over its estimate, and income only once complete', () => {
		expect(isOver('expense', { estimate: 100, actual: 101 }, false)).toBe(true);
		expect(isOver('expense', { estimate: 100, actual: 100 }, true)).toBe(false);
		expect(isOver('income', { estimate: 100, actual: 50 }, false)).toBe(false);
		expect(isOver('income', { estimate: 100, actual: 50 }, true)).toBe(true);
	});

	it('marks a forecast that only repeats the estimate', () => {
		expect(isWaiting({ estimate: 100, actual: 40, forecast: 100 }, false)).toBe(true);
		expect(isWaiting({ estimate: 100, actual: 100, forecast: 100 }, false)).toBe(false);
		expect(isWaiting({ estimate: 100, actual: 140, forecast: 140 }, false)).toBe(false);
		expect(isWaiting({ estimate: 100, actual: 40, forecast: 40 }, true)).toBe(false);
	});
});
