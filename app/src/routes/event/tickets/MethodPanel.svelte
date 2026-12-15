<script lang="ts">
	// One payment method: its name and the other names the sheet's payment column uses for it, its
	// fee (a fixed part and a percentage of the price, once per order or per ticket), and the
	// account its money arrives in. One method is the default, for tickets the sheet gives none
	// for; it, and a method something was paid with, cannot be deleted. Below, what it took in.
	import { untrack } from 'svelte';
	import { api, ApiError } from '#lib/api/index.ts';
	import type { AccountId } from '#lib/api/generated/AccountId.ts';
	import type { Cents } from '#lib/api/generated/Cents.ts';
	import type { ChargedPer } from '#lib/api/generated/ChargedPer.ts';
	import type { MethodId } from '#lib/api/generated/MethodId.ts';
	import type { PaymentMethodDraft } from '#lib/api/generated/PaymentMethodDraft.ts';
	import AmountField, { amountsRead } from '#lib/components/AmountField.svelte';
	import Button from '#lib/components/Button.svelte';
	import Icon from '#lib/components/Icon.svelte';
	import NamesField, { withAlias } from '#lib/components/NamesField.svelte';
	import Panel from '#lib/components/Panel.svelte';
	import Segmented from '#lib/components/Segmented.svelte';
	import Select from '#lib/components/Select.svelte';
	import TextField from '#lib/components/TextField.svelte';
	import { formatAmount } from '#lib/format.ts';
	import { session } from '#lib/state/session.svelte.ts';
	import { feeInput, parseFee } from '#lib/tickets.ts';

	let {
		id,
		name: initialName = '',
		onclose
	}: {
		/** The method being edited; null for a new one. */
		id: MethodId | null;
		/** The name a new method starts with, e.g. a payment value from the sheet. */
		name?: string;
		onclose: () => void;
	} = $props();

	const snapshot = $derived(session.event!.snapshot);
	const format = $derived(session.format);
	const method = $derived(snapshot.tickets.methods.find((m) => m.id === id) ?? null);
	const isDefault = $derived(!!method && snapshot.ticketSettings.defaultMethod === method.id);
	const accounts = $derived([
		// 0 is no account: ids start at 1.
		{ value: 0 as AccountId, label: 'None yet' },
		...snapshot.accounts
			.filter((a) => a.kind === 'asset')
			.map((a) => ({ value: a.id, label: a.name }))
	]);

	// --- form state, filled once: the page remounts the panel -----------------------------
	let name = $state('');
	let aliases = $state<string[]>([]);
	let alias = $state('');
	let fixed = $state<Cents | null>(null);
	let percent = $state('');
	let chargedPer = $state<ChargedPer>('order');
	let account = $state<AccountId | null>(null);
	let makeDefault = $state(false);
	untrack(() => {
		name = method?.name ?? initialName;
		aliases = [...(method?.aliases ?? [])];
		fixed = method?.fixed ?? 0;
		percent = method?.feeBp ? feeInput(method.feeBp, format) : '';
		chargedPer = method?.chargedPer ?? 'order';
		// A new method's money most likely arrives where the default's does.
		account =
			method?.account ??
			snapshot.tickets.methods.find((m) => m.id === snapshot.ticketSettings.defaultMethod)
				?.account ??
			null;
	});
	let fixedInvalid = $state(false);
	const values = () =>
		JSON.stringify([
			name,
			aliases,
			alias,
			fixed,
			fixedInvalid,
			percent,
			chargedPer,
			account,
			makeDefault
		]);
	const clean = values();
	let confirming = $state(false);
	let error = $state<{ field: string | null; message: string } | null>(null);

	const FIELDS = ['name', 'aliases', 'fixed', 'feeBp', 'account'];
	const fieldError = (field: string) => (error?.field?.startsWith(field) ? error.message : null);
	const inUse = $derived(
		!!method &&
			(method.tickets > 0 ||
				snapshot.tickets.paidWith.some((p) => p.method === method.id) ||
				snapshot.tickets.manualSales.some((s) => s.method === method.id))
	);

	function draft(): PaymentMethodDraft | null {
		const missing = (field: string, message: string) => ((error = { field, message }), null);
		const feeBp = parseFee(percent);
		if (feeBp === null) return missing('feeBp', 'enter a percentage, such as 2,99');
		aliases = withAlias(aliases, alias);
		alias = '';
		return {
			name,
			aliases,
			fixed: fixed ?? 0,
			feeBp,
			chargedPer,
			account,
			plannedBp: method?.plannedBp ?? 0
		};
	}

	async function save() {
		error = null;
		await amountsRead();
		if (fixedInvalid) return;
		const d = draft();
		if (!d) return;
		try {
			await session.change(async () => {
				if (method) {
					const opened = await api.updatePaymentMethod(method.id, d);
					return makeDefault ? api.setDefaultMethod(method.id) : opened;
				}
				const opened = await api.addPaymentMethod(d);
				if (!makeDefault) return opened;
				const added = opened.snapshot.tickets.methods.at(-1)!;
				return api.setDefaultMethod(added.id);
			});
			onclose();
		} catch (e) {
			if (!(e instanceof ApiError)) throw e;
			error = { field: e.field, message: e.message };
		}
	}

	async function remove() {
		if (!method) return;
		try {
			await session.change(() => api.deletePaymentMethod(method.id));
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

<Panel title={method ? method.name : 'New payment method'} {onclose} dirty={values() !== clean}>
	<fieldset disabled={session.closed}>
		<div class="form-field">
			<TextField
				label="Name"
				value={name}
				autofocus={!method}
				oninput={(v) => (name = v)}
				oncommit={(v) => (name = v ?? '')}
			/>
			{#if fieldError('name')}<span class="form-error">{fieldError('name')}</span>{/if}
		</div>

		<NamesField {name} bind:aliases bind:alias error={fieldError('aliases')} />

		<div class="two">
			<div class="form-field">
				<AmountField
					label="Fixed fee"
					value={fixed}
					{format}
					bind:invalid={fixedInvalid}
					oninput={(v) => (fixed = v)}
				/>
				{#if fieldError('fixed')}<span class="form-error">{fieldError('fixed')}</span>{/if}
			</div>
			<div class="form-field">
				<TextField
					label="Percentage"
					value={percent}
					placeholder="0"
					oninput={(v) => (percent = v)}
					oncommit={(v) => (percent = v ?? '')}
				/>
				{#if fieldError('feeBp')}<span class="form-error">{fieldError('feeBp')}</span>{/if}
			</div>
		</div>

		<div class="labelled">
			<span class="form-label">Charged</span>
			<Segmented
				label="Charged"
				value={chargedPer}
				options={[
					{ value: 'order' as ChargedPer, label: 'Once per order' },
					{ value: 'ticket' as ChargedPer, label: 'Per ticket' }
				]}
				onchange={(v) => (chargedPer = v)}
			/>
			<span class="hint">
				{chargedPer === 'order'
					? 'The percentage is of the whole order. Without order IDs, every ticket is an order.'
					: 'On every ticket, as if each were paid on its own.'}
			</span>
		</div>

		<div class="form-field">
			<Select
				label="Money arrives in"
				value={account ?? 0}
				options={accounts}
				onchange={(v) => (account = v || null)}
			/>
			{#if fieldError('account')}<span class="form-error">{fieldError('account')}</span>{/if}
		</div>

		<label class="toggle">
			<input
				type="checkbox"
				checked={isDefault || makeDefault}
				disabled={isDefault}
				onchange={(e) => (makeDefault = e.currentTarget.checked)}
			/>
			Default, for tickets the sheet gives no payment method for
		</label>
	</fieldset>

	{#if error && !FIELDS.some((f) => error?.field?.startsWith(f))}
		<p class="form-error">{error.message}</p>
	{/if}

	{#if method && method.tickets}
		<div class="figures">
			<div class="line">
				<span>{method.tickets} {method.tickets === 1 ? 'ticket' : 'tickets'}</span>
				<span>{formatAmount(method.gross, format)}</span>
			</div>
			<div class="line">
				<span>Fees</span><span>{formatAmount(-method.fees, format)}</span>
			</div>
		</div>
	{/if}

	{#snippet footer()}
		{#if session.closed}
			<span class="closed"><Icon name="lock" size={14} />Closed</span>
		{:else if confirming}
			<div class="form-confirm">
				<strong>Delete this payment method?</strong>
				<span class="grow"></span>
				<Button size="sm" kind="primary" onclick={remove}>Delete</Button>
				<Button size="sm" onclick={() => (confirming = false)}>Keep</Button>
			</div>
		{:else}
			<Button kind="primary" shortcut="⌘↵" onclick={save}>Save</Button>
			<span class="grow"></span>
			{#if isDefault}
				<span class="note">default · cannot delete</span>
			{:else if inUse}
				<span class="note">in use · cannot delete</span>
			{:else if method}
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

	.labelled {
		display: flex;
		flex-direction: column;
		gap: 6px;
	}

	.hint {
		font-size: var(--type-xs);
		color: var(--color-ink-muted);
	}

	.toggle {
		display: flex;
		align-items: center;
		gap: 8px;
		font-size: 13px;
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
