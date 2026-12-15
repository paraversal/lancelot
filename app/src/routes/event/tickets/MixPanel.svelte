<script lang="ts">
	// The mix the expected fee per ticket is worked out from (R-TKT-9): each payment method's share
	// of the tickets and the tickets per order. Planned here; once tickets sell, what sold counts.
	// Planning data only (R-BUD-5): it moves the budget's fees on ticket income and break-even.
	import { untrack } from 'svelte';
	import { api, ApiError } from '#lib/api/index.ts';
	import Button from '#lib/components/Button.svelte';
	import Icon from '#lib/components/Icon.svelte';
	import Panel from '#lib/components/Panel.svelte';
	import TextField from '#lib/components/TextField.svelte';
	import { formatAmount } from '#lib/format.ts';
	import { session } from '#lib/state/session.svelte.ts';
	import {
		averagePrice,
		expectedRate,
		feeInput,
		feeOn,
		formatFee,
		formatHundredths,
		methodDraft,
		methodFee,
		parseFee,
		parseOrderSize
	} from '#lib/tickets.ts';

	let { onclose }: { onclose: () => void } = $props();

	const snapshot = $derived(session.event!.snapshot);
	const format = $derived(session.format);
	const tickets = $derived(snapshot.tickets);
	const mix = $derived(tickets.feeMix);
	// Without order IDs every ticket is booked as its own payment, so planning does the same.
	const noOrders = $derived(tickets.orderIds === false);

	let shares = $state<Record<number, string>>({});
	let size = $state('');
	untrack(() => {
		shares = Object.fromEntries(
			tickets.methods.map((m) => [m.id, m.plannedBp ? feeInput(m.plannedBp, format) : ''])
		);
		size = formatHundredths(snapshot.ticketSettings.plannedOrderSize, format);
	});
	const values = () => JSON.stringify([shares, size]);
	const clean = values();
	let error = $state<{ field: string | null; message: string } | null>(null);
	const fieldError = (field: string) => (error?.field === field ? error.message : null);

	const parsed = $derived(
		Object.fromEntries(tickets.methods.map((m) => [m.id, parseFee(shares[m.id] ?? '')]))
	);
	const parsedSize = $derived(noOrders ? 100 : parseOrderSize(size));
	// What the typed values come to, before they are saved.
	const preview = $derived(
		Object.values(parsed).every((v) => v !== null) && parsedSize !== null
			? expectedRate(
					tickets.methods,
					snapshot.ticketSettings.shopFee,
					parsed as Record<number, number>,
					parsedSize
				)
			: null
	);
	const average = $derived(averagePrice(tickets.tiers));
	const total = $derived(Object.values(parsed).reduce<number>((n, v) => n + (v ?? 0), 0));
	const shareOf = (id: number) => mix.shares.find((s) => s.method === id)?.shareBp ?? 0;

	async function save() {
		error = null;
		for (const m of tickets.methods) {
			const bp = parsed[m.id];
			if (bp === null || bp > 10000) {
				error = { field: `share-${m.id}`, message: 'enter a share up to 100 %' };
				return;
			}
		}
		if (parsedSize === null) {
			error = { field: 'size', message: 'enter at least 1, such as 1,5' };
			return;
		}
		try {
			for (const m of tickets.methods) {
				const bp = parsed[m.id]!;
				if (bp !== m.plannedBp)
					await session.change(() =>
						api.updatePaymentMethod(m.id, { ...methodDraft(m), plannedBp: bp })
					);
			}
			if (!noOrders && parsedSize !== snapshot.ticketSettings.plannedOrderSize)
				await session.change(() => api.setPlannedOrderSize(parsedSize));
			onclose();
		} catch (e) {
			if (!(e instanceof ApiError)) throw e;
			error = { field: e.field, message: e.message };
		}
	}

	function keydown(e: KeyboardEvent) {
		if (e.key === 'Enter' && (e.metaKey || e.ctrlKey) && !session.closed) {
			e.preventDefault();
			save();
		}
	}
</script>

<svelte:window onkeydown={keydown} />

<Panel title="Expected fee" {onclose} dirty={values() !== clean}>
	<div class="figures">
		<div>
			<span class="form-label">Per ticket</span>{methodFee(tickets.expectedFee, format)}
		</div>
		{#if average}
			<div>
				<span class="form-label">At {formatAmount(average, format)}</span>{formatAmount(
					feeOn(tickets.expectedFee, average),
					format
				)}
			</div>
		{/if}
	</div>

	{#if mix.actual}
		<p class="hint" data-testid="actual-mix">
			Tickets have sold, so the expected fee follows what sold:
			{tickets.methods
				.filter((m) => shareOf(m.id))
				.map((m) => `${formatFee(shareOf(m.id), format)} ${m.name}`)
				.join(', ')}{noOrders
				? ''
				: `, ${formatHundredths(mix.orderSize, format)} tickets per order`}. The plan below counts
			while nothing has sold.
		</p>
	{:else}
		<p class="hint">
			How tickets are expected to be paid. The shares count relative to each other; when none is
			set, every method counts the same.
		</p>
	{/if}

	<fieldset disabled={session.closed}>
		<div class="shares" role="group" aria-label="Planned shares">
			{#each tickets.methods as m (m.id)}
				<div class="form-field">
					<TextField
						label={m.name}
						value={shares[m.id] ?? ''}
						placeholder="0"
						oninput={(v) => (shares = { ...shares, [m.id]: v })}
						oncommit={(v) => (shares = { ...shares, [m.id]: v ?? '' })}
					/>
					{#if fieldError(`share-${m.id}`)}<span class="form-error"
							>{fieldError(`share-${m.id}`)}</span
						>{/if}
				</div>
			{/each}
		</div>
		{#if total > 0 && total !== 10000}
			<p class="hint">Together {formatFee(total, format)}: each counts as its part of that.</p>
		{/if}
		<div class="form-field">
			{#if noOrders}
				<span class="form-label">Tickets per order</span>
				<span>1</span>
				<span class="note"
					>The sheet has no order IDs, so every ticket is booked as its own payment.</span
				>
			{:else}
				<TextField
					label="Tickets per order"
					value={size}
					oninput={(v) => (size = v)}
					oncommit={(v) => (size = v ?? '')}
				/>
			{/if}
			{#if fieldError('size')}<span class="form-error">{fieldError('size')}</span>{/if}
		</div>
		{#if preview && !mix.actual}
			<p class="hint" data-testid="mix-preview">
				Expected: {methodFee(preview, format)} per ticket{average
					? `, ${formatAmount(feeOn(preview, average), format)} at ${formatAmount(average, format)}`
					: ''}.
			</p>
		{/if}
	</fieldset>

	{#if error && !(error.field ?? '').match(/^(share-|size)/)}
		<p class="form-error">{error.message}</p>
	{/if}

	{#snippet footer()}
		{#if session.closed}
			<span class="closed"><Icon name="lock" size={14} />Closed</span>
		{:else}
			<Button kind="primary" shortcut="⌘↵" onclick={save}>Save</Button>
		{/if}
	{/snippet}
</Panel>

<style>
	.figures {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--spacing-3);
	}

	.figures div {
		display: flex;
		flex-direction: column;
	}

	.hint,
	.note {
		margin: 0;
		font-size: 13px;
		color: var(--color-ink-muted);
	}

	.shares {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--spacing-3);
	}

	.closed {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		font-size: 13px;
		font-weight: 600;
		color: var(--color-ink-muted);
	}
</style>
