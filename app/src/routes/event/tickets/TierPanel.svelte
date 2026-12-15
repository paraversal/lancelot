<script lang="ts">
	// One ticket tier (R-TKT-1, R-TKT-2): name, price, quota and the other names the sheet uses for
	// it. Fees belong to the payment methods: the form shows what one ticket is expected to pay, in
	// all and per method. Below, what it sold and earned. A tier with imported or
	// sold tickets cannot be deleted.
	import { untrack } from 'svelte';
	import { api, ApiError } from '#lib/api/index.ts';
	import type { Cents } from '#lib/api/generated/Cents.ts';
	import type { TierDraft } from '#lib/api/generated/TierDraft.ts';
	import type { TierId } from '#lib/api/generated/TierId.ts';
	import AmountField, { amountsRead } from '#lib/components/AmountField.svelte';
	import Button from '#lib/components/Button.svelte';
	import Icon from '#lib/components/Icon.svelte';
	import NamesField, { withAlias } from '#lib/components/NamesField.svelte';
	import Panel from '#lib/components/Panel.svelte';
	import TextField from '#lib/components/TextField.svelte';
	import { formatAmount } from '#lib/format.ts';
	import { session } from '#lib/state/session.svelte.ts';
	import { expectedRate, feeOn, parseCount } from '#lib/tickets.ts';

	let {
		id,
		name: initialName = '',
		onclose
	}: {
		/** The tier being edited; null for a new one. */
		id: TierId | null;
		/** The name a new tier starts with, e.g. an unknown tier from the sheet. */
		name?: string;
		onclose: () => void;
	} = $props();

	const snapshot = $derived(session.event!.snapshot);
	const format = $derived(session.format);
	const tier = $derived(snapshot.tickets.tiers.find((t) => t.id === id) ?? null);

	// --- form state, filled once: the page remounts the panel -----------------------------
	let name = $state('');
	let price = $state<Cents | null>(null);
	let quota = $state('');
	let aliases = $state<string[]>([]);
	let alias = $state('');
	untrack(() => {
		name = tier?.name ?? initialName;
		price = tier?.price ?? null;
		quota = tier?.quota?.toString() ?? '';
		aliases = [...(tier?.aliases ?? [])];
	});
	let priceInvalid = $state(false);
	const values = () => JSON.stringify([name, price, priceInvalid, quota, aliases, alias]);
	const clean = values();
	let confirming = $state(false);
	let error = $state<{ field: string | null; message: string } | null>(null);

	// What one ticket at the typed price is expected to pay, as the planning figures count it.
	const tickets = $derived(snapshot.tickets);
	const expectedFee = $derived(price !== null && price > 0 ? feeOn(tickets.expectedFee, price) : 0);
	const perMethod = $derived.by(() => {
		const p = price;
		if (p === null || p <= 0 || tickets.methods.length < 2) return [];
		return tickets.methods.map((m) => ({
			id: m.id,
			name: m.name,
			fee: feeOn(
				expectedRate([m], snapshot.ticketSettings.shopFee, {}, tickets.feeMix.orderSize),
				p
			)
		}));
	});

	const fieldError = (field: string) => (error?.field?.startsWith(field) ? error.message : null);
	const inUse = $derived(
		!!tier &&
			(snapshot.tickets.imports.some((i) => i.counts.some((c) => c.tier === tier.id)) ||
				snapshot.tickets.manualSales.some((m) => m.tier === tier.id))
	);

	function draft(): TierDraft | null {
		const missing = (field: string, message: string) => ((error = { field, message }), null);
		if (price === null) return missing('price', 'enter a price');
		const q = parseCount(quota);
		if (Number.isNaN(q)) return missing('quota', 'enter a whole number');
		aliases = withAlias(aliases, alias);
		alias = '';
		return { name, price, quota: q, aliases };
	}

	async function save() {
		error = null;
		await amountsRead();
		if (priceInvalid) return;
		const d = draft();
		if (!d) return;
		try {
			await session.change(() => (tier ? api.updateTier(tier.id, d) : api.addTier(d)));
			onclose();
		} catch (e) {
			if (!(e instanceof ApiError)) throw e;
			error = { field: e.field, message: e.message };
		}
	}

	async function remove() {
		if (!tier) return;
		try {
			await session.change(() => api.deleteTier(tier.id));
			onclose();
		} catch (e) {
			if (!(e instanceof ApiError)) throw e;
			confirming = false;
			error = { field: null, message: e.message };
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

<Panel title={tier ? tier.name : 'New tier'} {onclose} dirty={values() !== clean}>
	<fieldset disabled={session.closed}>
		<div class="form-field">
			<TextField
				label="Name"
				value={name}
				autofocus={!tier}
				oninput={(v) => (name = v)}
				oncommit={(v) => (name = v ?? '')}
			/>
			{#if fieldError('name')}<span class="form-error">{fieldError('name')}</span>{/if}
		</div>

		<div class="two">
			<div class="form-field">
				<AmountField
					label="Price"
					value={price}
					{format}
					previewBelow
					bind:invalid={priceInvalid}
					oninput={(v) => (price = v)}
				/>
				{#if fieldError('price')}<span class="form-error">{fieldError('price')}</span>{/if}
			</div>
			<div class="form-field">
				<TextField
					label="Quota"
					value={quota}
					oninput={(v) => (quota = v)}
					oncommit={(v) => (quota = v ?? '')}
				/>
				{#if fieldError('quota')}<span class="form-error">{fieldError('quota')}</span>{/if}
			</div>
		</div>

		<NamesField {name} bind:aliases bind:alias error={fieldError('aliases')} />
	</fieldset>

	{#if price !== null && price > 0 && !priceInvalid}
		<div class="figures" role="group" aria-label="Per ticket">
			<div class="line">
				<span>Expected fee per ticket</span><span
					>{expectedFee ? formatAmount(-expectedFee, format) : '–'}</span
				>
			</div>
			{#each perMethod as m (m.id)}
				<div class="line method">
					<span>Paid with {m.name}</span><span>{m.fee ? formatAmount(-m.fee, format) : '–'}</span>
				</div>
			{/each}
			<div class="line net">
				<span>Net per ticket</span><span>{formatAmount(price - expectedFee, format)}</span>
			</div>
		</div>
	{/if}

	{#if error && !['name', 'price', 'quota', 'aliases'].some((f) => error?.field?.startsWith(f))}
		<p class="form-error">{error.message}</p>
	{/if}

	{#if tier?.unresolved}
		<p class="unresolved">{tier.unresolved} removed, not counted until resolved</p>
	{/if}

	{#if tier && tier.sold}
		<div class="figures">
			<div class="line">
				<span
					>{tier.sold} sold · {[
						tier.sheet || !tier.manual ? `${tier.sheet} sheet` : null,
						tier.cancelled ? `${tier.cancelled} cancelled` : null,
						tier.manual ? `${tier.manual} manual` : null
					]
						.filter(Boolean)
						.join(', ')}</span
				>
				<span>{formatAmount(tier.gross, format)}</span>
			</div>
			{#if tier.fees}
				<div class="line">
					<span>Ticket fees</span><span>{formatAmount(-tier.fees, format)}</span>
				</div>
			{/if}
			{#if tier.refunds}
				<div class="line">
					<span>Refunds</span><span>{formatAmount(-tier.refunds, format)}</span>
				</div>
			{/if}
			<div class="line net">
				<span>Net</span><span>{formatAmount(tier.net, format)}</span>
			</div>
		</div>
	{/if}

	{#snippet footer()}
		{#if session.closed}
			<span class="closed"><Icon name="lock" size={14} />Closed</span>
		{:else if confirming}
			<div class="form-confirm">
				<strong>Delete this tier?</strong>
				<span class="grow"></span>
				<Button size="sm" kind="primary" onclick={remove}>Delete</Button>
				<Button size="sm" onclick={() => (confirming = false)}>Keep</Button>
			</div>
		{:else}
			<Button kind="primary" shortcut="⌘↵" onclick={save}>Save</Button>
			<span class="grow"></span>
			{#if inUse}
				<span class="note">in use · cannot delete</span>
			{:else if tier}
				<Button size="sm" onclick={() => (confirming = true)}>Delete</Button>
			{/if}
		{/if}
	{/snippet}
</Panel>

<style>
	.two {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--spacing-3);
	}

	.figures {
		display: flex;
		flex-direction: column;
		border-top: 1px solid var(--color-rule);
	}

	.line {
		display: flex;
		justify-content: space-between;
		min-height: 32px;
		align-items: center;
		font-size: 13px;
		color: var(--color-ink-muted);
	}

	.line span:last-child {
		color: var(--color-ink);
	}

	.line.method {
		padding-left: var(--spacing-3);
		min-height: 24px;
	}

	.unresolved {
		margin: 0;
		font-size: 13px;
		color: var(--color-attention);
	}

	.line.net {
		border-top: 1px solid var(--color-rule);
		font-size: var(--type-sm);
		font-weight: 600;
		color: var(--color-ink);
	}

	.note {
		font-size: var(--type-xs);
		color: var(--color-ink-muted);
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
