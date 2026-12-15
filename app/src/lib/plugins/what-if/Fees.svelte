<script lang="ts">
	// How tickets are paid: each payment method's share and the tickets per order, as sliders, with
	// the fee per ticket they lead to. With two methods one slider moves both shares.
	import { formatAmount } from '../../format';
	import type { NumberFormat } from '../../api/generated/NumberFormat';
	import type { FeeRate } from '../api';
	import type { FeeKnob } from './scenario';

	let {
		knob,
		shares,
		orderSize,
		rate,
		format,
		onshares,
		onorders
	}: {
		knob: FeeKnob;
		/** Each method's share in the scenario, basis points relative to the others. */
		shares: Record<number, number>;
		orderSize: number;
		rate: FeeRate;
		format: NumberFormat;
		onshares: (shares: Record<number, number>) => void;
		onorders: (size: number) => void;
	} = $props();

	const decimal = (n: number) => (format === 'de' ? String(n).replace('.', ',') : String(n));
	const withSign = (n: number) => (format === 'de' ? `${decimal(n)} %` : `${decimal(n)}%`);
	// A share to a tenth of a percent; a fee exactly, as the app writes it.
	const percent = (bp: number) => withSign(Math.round(bp / 10) / 10);
	const rateText = (r: FeeRate) =>
		[r.fixed ? formatAmount(r.fixed, format) : null, r.feeBp ? withSign(r.feeBp / 100) : null]
			.filter(Boolean)
			.join(' + ') || 'No fee';
	const total = $derived(knob.methods.reduce((n, m) => n + (shares[m.id] ?? 0), 0));
	// A method's part of all tickets, whatever the shares add up to.
	const part = (id: number) => (total ? ((shares[id] ?? 0) * 10000) / total : 0);
	const [first, second] = $derived(knob.methods);
	const moved = $derived(rate.fixed !== knob.base.fixed || rate.feeBp !== knob.base.feeBp);
</script>

<div class="fees">
	{#if knob.methods.length === 2}
		<div class="row">
			<label class="name" for="fees-share">{first.name}</label>
			<input
				id="fees-share"
				type="range"
				min="0"
				max="10000"
				step="500"
				value={Math.round(part(first.id))}
				oninput={(e) => {
					const v = e.currentTarget.valueAsNumber;
					onshares({ [first.id]: v, [second.id]: 10000 - v });
				}}
			/>
			<span class="value" data-testid="plugin-what-if-share"
				>{percent(part(first.id))} · {second.name} {percent(part(second.id))}</span
			>
		</div>
	{:else if knob.methods.length > 2}
		{#each knob.methods as m (m.id)}
			<div class="row">
				<label class="name" for="fees-share-{m.id}">{m.name}</label>
				<input
					id="fees-share-{m.id}"
					type="range"
					min="0"
					max="10000"
					step="500"
					value={shares[m.id] ?? 0}
					oninput={(e) => onshares({ ...shares, [m.id]: e.currentTarget.valueAsNumber })}
				/>
				<span class="value">{percent(part(m.id))}</span>
			</div>
		{/each}
	{/if}
	{#if knob.orderIds}
		<div class="row">
			<label class="name" for="fees-orders">Tickets per order</label>
			<input
				id="fees-orders"
				type="range"
				min="100"
				max={knob.maxOrderSize}
				step="10"
				value={orderSize}
				oninput={(e) => onorders(e.currentTarget.valueAsNumber)}
			/>
			<span class="value" data-testid="plugin-what-if-order-size">{decimal(orderSize / 100)}</span>
		</div>
	{/if}
	<span class="label" data-testid="plugin-what-if-fee"
		>{rateText(rate)} per ticket{moved
			? `, ${rateText(knob.base)} ${knob.actual ? 'as sold so far' : 'as planned'}`
			: knob.actual
				? ', as sold so far'
				: ', as planned'}</span
	>
</div>

<style>
	.fees {
		display: flex;
		flex-direction: column;
		gap: var(--spacing-2);
	}

	.row {
		display: grid;
		grid-template-columns: 120px minmax(0, 1fr) auto;
		align-items: center;
		gap: var(--spacing-4);
	}

	.name {
		font-weight: 600;
	}

	input[type='range'] {
		width: 100%;
		accent-color: var(--color-ink);
	}

	.value {
		font-variant-numeric: tabular-nums;
		white-space: nowrap;
	}

	.label {
		font-size: var(--type-xs);
		color: var(--color-ink-muted);
	}

	@container (width < 560px) {
		.row {
			grid-template-columns: minmax(0, 1fr) auto;
		}

		.row input {
			grid-column: 1 / -1;
			grid-row: 2;
		}
	}
</style>
