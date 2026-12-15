<script lang="ts">
	// People (R-PER-3): advanced, held, settled and the net balance per person, with totals.
	// A person opens in the panel; "Settle" there opens the settle entry. Suppliers follow, with
	// what they invoiced, what was paid and what the event still owes them.
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import BalanceCell from '#lib/components/BalanceCell.svelte';
	import Button from '#lib/components/Button.svelte';
	import Icon from '#lib/components/Icon.svelte';
	import EntryPanel from '#lib/entry/EntryPanel.svelte';
	import { formatAmount } from '#lib/format.ts';
	import { dueText } from '#lib/invoices.ts';
	import { session } from '#lib/state/session.svelte.ts';
	import NewPersonPanel from './NewPersonPanel.svelte';
	import PersonPanel from './PersonPanel.svelte';

	const snapshot = $derived(session.event!.snapshot);
	const format = $derived(session.format);
	const people = $derived([...snapshot.persons].sort((a, b) => a.name.localeCompare(b.name)));
	const totals = $derived(snapshot.personTotals);
	const suppliers = $derived([...snapshot.suppliers].sort((a, b) => a.name.localeCompare(b.name)));
	// The earliest due date a supplier's unpaid invoices have.
	const nextDue = (id: number) =>
		dueText(snapshot.openInvoices.find((i) => i.supplier === id && i.due)?.due ?? null, format);

	let selected = $state<number | null>(null);
	let editing = $state(false);
	let settling = $state(false);
	// A person is written only once their name is saved; until then this is a blank panel.
	let creating = $state<'person' | 'supplier' | null>(null);
	const person = $derived(
		people.find((p) => p.account === selected) ??
			suppliers.find((p) => p.account === selected) ??
			null
	);
	const isSupplier = $derived(suppliers.some((p) => p.account === selected));
	// Both lists, in the order they show, for the arrow keys.
	const rows = $derived([...people, ...suppliers]);

	const cell = (c: number) => (c === 0 ? '–' : formatAmount(c, format));

	// Opened from the overview's open items: `/event/people?person=7` (a supplier too), from a
	// payout without a method straight into editing: `/event/people?person=7&edit`, and from the
	// unpaid invoices straight into paying them: `/event/people?person=9&pay`.
	onMount(() => {
		const id = Number(page.url.searchParams.get('person'));
		if (!rows.some((p) => p.account === id)) return;
		open(id);
		editing = page.url.searchParams.has('edit') && !session.closed;
		settling = page.url.searchParams.has('pay') && !session.closed;
	});

	function open(id: number) {
		selected = id;
		editing = false;
		settling = false;
		creating = null;
	}

	function add(kind: 'person' | 'supplier') {
		selected = null;
		editing = false;
		settling = false;
		creating = kind;
	}

	function keydown(e: KeyboardEvent) {
		const target = e.target instanceof Element ? e.target : null;
		if (
			creating ||
			target?.closest('input, textarea, select') ||
			e.metaKey ||
			e.ctrlKey ||
			!rows.length
		)
			return;
		if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
		e.preventDefault();
		const at = rows.findIndex((p) => p.account === selected);
		const next = e.key === 'ArrowDown' ? Math.min(rows.length - 1, at + 1) : Math.max(0, at - 1);
		open(rows[next].account);
	}
</script>

<svelte:window onkeydown={keydown} />

<div class="people">
	<section class="table">
		<header>
			<h1>People</h1>
			<div class="actions">
				{#if snapshot.payouts.payouts.length || snapshot.payouts.repayments.length}
					<Button
						icon="file"
						shortcut={formatAmount(snapshot.payouts.payoutTotal, format)}
						label="Payouts"
						hint="Payouts {formatAmount(snapshot.payouts.payoutTotal, format)}"
						onclick={() => goto('/event/people/payouts')}
					>
						Payouts
					</Button>
				{/if}
				{#if !session.closed}
					<Button icon="plus" label="Supplier" hint="New supplier" onclick={() => add('supplier')}
						>Supplier</Button
					>
					<Button
						kind="primary"
						icon="plus"
						label="Person"
						hint="New person"
						onclick={() => add('person')}>Person</Button
					>
				{/if}
			</div>
		</header>

		{#if people.length}
			<div class="rows" role="table">
				<div class="row head" role="row">
					<span class="name"></span>
					<span class="num">Advanced</span>
					<span class="num minor">Holds</span>
					<span class="num minor">Settled</span>
					<span class="balance">Balance</span>
				</div>
				{#each people as p (p.account)}
					<button
						type="button"
						class="row"
						class:selected={selected === p.account}
						role="row"
						onclick={() => open(p.account)}
					>
						<span class="name">
							<span class="person">{p.name}</span>
							{#if p.summary.net > 0 && !p.iban && !p.otherMethod}
								<span class="missing"><Icon name="warn" size={14} />No method</span>
							{/if}
						</span>
						<span class="num">{cell(p.summary.advanced)}</span>
						<span class="num minor">{cell(p.summary.held)}</span>
						<span class="num minor">{cell(p.summary.settled)}</span>
						<span class="balance"><BalanceCell net={p.summary.net} {format} /></span>
					</button>
				{/each}
				<div class="row totals" role="row">
					<span class="name muted"
						>{people.length === 1 ? '1 person' : `${people.length} people`}</span
					>
					<span class="num">{cell(totals.advanced)}</span>
					<span class="num minor">{cell(totals.held)}</span>
					<span class="num minor">{cell(totals.settled)}</span>
					<span class="balance"
						><span class="muted">net</span> {formatAmount(totals.net, format)}</span
					>
				</div>
			</div>
		{/if}

		{#if suppliers.length}
			<div class="rows" role="table" aria-label="Suppliers">
				<div class="row head" role="row">
					<span class="name"><h2>Suppliers</h2></span>
					<span class="num">Invoiced</span>
					<span class="num minor">Paid</span>
					<span class="balance">Unpaid</span>
				</div>
				{#each suppliers as p (p.account)}
					{@const due = p.summary.net > 0 ? nextDue(p.account) : null}
					<button
						type="button"
						class="row"
						class:selected={selected === p.account}
						role="row"
						onclick={() => open(p.account)}
					>
						<span class="name">
							<span class="person">{p.name}</span>
							{#if due}
								<span class="due" class:missing={due.overdue}>{due.text}</span>
							{/if}
						</span>
						<span class="num">{cell(p.summary.invoiced)}</span>
						<span class="num minor">{cell(p.summary.paid)}</span>
						<span class="balance"><BalanceCell net={p.summary.net} {format} /></span>
					</button>
				{/each}
			</div>
		{/if}
	</section>

	{#if creating}
		<NewPersonPanel
			supplier={creating === 'supplier'}
			onclose={() => (creating = null)}
			oncreated={() => (creating = null)}
		/>
	{:else if person && settling}
		{#key person.account}
			<EntryPanel
				txn={null}
				settle={person.account}
				previewing={null}
				onpreview={() => {}}
				onclose={() => (settling = false)}
				onsaved={(id) => id !== null && (settling = false)}
			/>
		{/key}
	{:else if person}
		{#key person.account}
			<PersonPanel
				{person}
				supplier={isSupplier}
				bind:editing
				onclose={() => (selected = null)}
				onsettle={() => (settling = true)}
			/>
		{/key}
	{/if}
</div>

<style>
	.people {
		display: flex;
		height: 100%;
	}

	.table {
		display: flex;
		flex-direction: column;
		gap: var(--spacing-6);
		flex: 1;
		min-width: 0;
		padding: var(--spacing-10) var(--spacing-8) var(--spacing-10) var(--spacing-10);
		overflow: auto;
		container-type: inline-size;
	}

	header {
		display: flex;
		flex: none;
		align-items: center;
		justify-content: space-between;
		gap: var(--spacing-2) var(--spacing-3);
		min-height: 40px;
	}

	.actions {
		display: flex;
		align-items: center;
		justify-content: flex-end;
		gap: var(--spacing-2);
		margin-left: auto;
	}

	/* A narrow window, or a panel beside it, keeps the actions on one line by showing their icons
	alone; each keeps its label for screen readers and as a tooltip. */
	@container (max-width: 460px) {
		.actions :global(.label),
		.actions :global(kbd) {
			display: none;
		}

		.actions :global(button[data-press]) {
			padding: 0 10px;
		}
	}

	h1 {
		margin: 0;
		font-size: var(--type-lg);
		font-weight: 600;
	}

	.rows {
		display: flex;
		flex-direction: column;
	}

	.row {
		display: flex;
		align-items: center;
		gap: var(--spacing-3);
		height: 40px;
		padding: 0 8px;
		border: none;
		border-bottom: 1px solid var(--color-rule);
		background: none;
		text-align: left;
		cursor: pointer;
	}

	.row.head {
		height: auto;
		padding-bottom: 6px;
		font-size: var(--type-xs);
		color: var(--color-ink-muted);
		cursor: default;
	}

	.row.selected {
		border-radius: var(--radius-sm);
		background: var(--color-marker);
		font-weight: 600;
	}

	.row.totals {
		height: auto;
		padding-top: 10px;
		padding-bottom: 10px;
		border-bottom: none;
		font-weight: 600;
		cursor: default;
	}

	.name {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		align-content: center;
		column-gap: var(--spacing-2);
		row-gap: 2px;
		flex: 1;
		/* Wide enough for the warning, so it wraps under the name rather than into the amounts. */
		min-width: 80px;
		overflow: hidden;
		line-height: 1.2;
	}

	.person {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.missing {
		display: inline-flex;
		flex: none;
		align-items: center;
		gap: 4px;
		white-space: nowrap;
		font-size: var(--type-xs);
		font-weight: 600;
		color: var(--color-attention);
	}

	.num {
		width: 100px;
		flex: none;
		text-align: right;
	}

	.balance {
		display: flex;
		justify-content: flex-end;
		align-items: center;
		gap: 6px;
		width: 140px;
		flex: none;
	}

	/* Beside a panel, or in a narrow window: what was advanced and the balance, which the panel
	breaks down further. */
	@container (max-width: 560px) {
		.minor {
			display: none;
		}

		.num {
			width: 88px;
		}

		.balance {
			width: 120px;
		}
	}

	h2 {
		margin: 0;
		font-size: var(--type-md);
		font-weight: 600;
		color: var(--color-ink);
	}

	.due {
		flex: none;
		white-space: nowrap;
		font-size: var(--type-xs);
		color: var(--color-ink-muted);
	}

	.muted {
		font-size: 13px;
		font-weight: 400;
		color: var(--color-ink-muted);
	}
</style>
