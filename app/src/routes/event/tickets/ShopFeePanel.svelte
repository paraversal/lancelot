<script lang="ts">
	// The shop fee: what the ticket shop keeps of every ticket from the sheet, whatever it was paid
	// with, on top of the payment method's fee. Manual sales don't pay it. 0 by default.
	import { untrack } from 'svelte';
	import { api, ApiError } from '#lib/api/index.ts';
	import type { Cents } from '#lib/api/generated/Cents.ts';
	import AmountField, { amountsRead } from '#lib/components/AmountField.svelte';
	import Button from '#lib/components/Button.svelte';
	import Icon from '#lib/components/Icon.svelte';
	import Panel from '#lib/components/Panel.svelte';
	import TextField from '#lib/components/TextField.svelte';
	import { session } from '#lib/state/session.svelte.ts';
	import { feeInput, parseFee } from '#lib/tickets.ts';

	let { onclose }: { onclose: () => void } = $props();

	const snapshot = $derived(session.event!.snapshot);
	const format = $derived(session.format);

	let fixed = $state<Cents | null>(null);
	let percent = $state('');
	untrack(() => {
		const fee = snapshot.ticketSettings.shopFee;
		fixed = fee.fixed;
		percent = fee.feeBp ? feeInput(fee.feeBp, format) : '';
	});
	let fixedInvalid = $state(false);
	const values = () => JSON.stringify([fixed, fixedInvalid, percent]);
	const clean = values();
	let error = $state<{ field: string | null; message: string } | null>(null);
	const fieldError = (field: string) => (error?.field === field ? error.message : null);

	async function save() {
		error = null;
		await amountsRead();
		if (fixedInvalid) return;
		const feeBp = parseFee(percent);
		if (feeBp === null) {
			error = { field: 'feeBp', message: 'enter a percentage, such as 2,99' };
			return;
		}
		try {
			await session.change(() => api.setShopFee({ fixed: fixed ?? 0, feeBp }));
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

<Panel title="Shop fee" {onclose} dirty={values() !== clean}>
	<p class="hint">
		What the ticket shop keeps of every ticket from the sheet, on top of the payment method's fee.
		Manual sales don't pay it.
	</p>
	<fieldset disabled={session.closed}>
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
	</fieldset>

	{#if error && !['fixed', 'feeBp'].includes(error.field ?? '')}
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
	.hint {
		margin: 0;
		font-size: 13px;
		color: var(--color-ink-muted);
	}

	.two {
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
