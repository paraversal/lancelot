<script lang="ts" module>
	/** `aliases` with `text` added, unless it is empty or already there (case ignored). */
	export function withAlias(aliases: string[], text: string): string[] {
		const a = text.trim();
		return a && !aliases.some((x) => x.toLowerCase() === a.toLowerCase())
			? [...aliases, a]
			: aliases;
	}
</script>

<script lang="ts">
	// The names a sheet may use for something (a tier, a payment method): its own name as a fixed
	// chip, the other names as chips to remove, and an input that adds one on Enter or blur.
	import Icon from './Icon.svelte';

	let {
		name,
		aliases = $bindable(),
		alias = $bindable(''),
		label = 'Names in the sheet',
		error = null
	}: {
		/** Its own name, which always matches. */
		name: string;
		aliases: string[];
		/** The name being typed, not yet added. */
		alias?: string;
		label?: string;
		error?: string | null;
	} = $props();

	function add() {
		aliases = withAlias(aliases, alias);
		alias = '';
	}
</script>

<div class="form-field">
	<span class="form-label">{label}</span>
	<div class="names" class:invalid={!!error}>
		{#if name.trim()}<span class="chip">{name.trim()}</span>{/if}
		{#each aliases as a, i (a)}
			<span class="chip">
				{a}
				<button
					type="button"
					aria-label="Remove {a}"
					onclick={() => (aliases = aliases.filter((_, j) => j !== i))}
				>
					<Icon name="x" size={12} />
				</button>
			</span>
		{/each}
		<input
			aria-label="Another name in the sheet"
			bind:value={alias}
			onkeydown={(e) => {
				if (e.key === 'Enter' && !e.metaKey && !e.ctrlKey) {
					e.preventDefault();
					add();
				} else if (e.key === 'Backspace' && !alias && aliases.length) {
					aliases = aliases.slice(0, -1);
				}
			}}
			onblur={add}
		/>
	</div>
	{#if error}<span class="form-error">{error}</span>{/if}
</div>

<style>
	.names {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 6px;
		min-height: 36px;
		padding: 5px 6px;
		border: 1px solid var(--color-rule);
		border-radius: var(--radius-field);
		background: var(--color-field);
	}

	.names:focus-within {
		border-color: var(--color-ink);
	}

	.names.invalid {
		border-color: var(--color-minus);
	}

	.chip {
		display: inline-flex;
		align-items: center;
		gap: 4px;
		height: 24px;
		padding: 0 8px;
		border-radius: var(--radius-sm);
		background: var(--color-paper-sunk);
		font-size: 13px;
	}

	.chip button {
		display: flex;
		padding: 0;
		border: none;
		background: none;
		color: var(--color-ink-muted);
		cursor: pointer;
	}

	.chip button:hover {
		color: var(--color-ink);
	}

	.names input {
		flex: 1;
		min-width: 60px;
		height: 24px;
		padding: 0 4px;
		border: none;
		outline: none;
		background: none;
		font: inherit;
		font-size: 13px;
	}
</style>
