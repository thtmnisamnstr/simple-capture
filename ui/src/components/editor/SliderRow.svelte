<script lang="ts">
  let {
    label,
    value,
    min = 0,
    max = 1,
    step = 0.01,
    shown = `${Math.round(value * 100)}%`,
    reset = undefined,
    disabled = false,
    oninput,
  }: {
    label: string;
    value: number;
    min?: number;
    max?: number;
    step?: number;
    shown?: string;
    /** What a double-click puts it back to. */
    reset?: number;
    disabled?: boolean;
    oninput: (v: number) => void;
  } = $props();
</script>

<div class="grow">
  <span class="glabel">{label}</span>
  <span class="gcontrol">
    <input
      type="range"
      {min}
      {max}
      {step}
      {value}
      {disabled}
      aria-label={label}
      aria-valuetext={shown}
      title={reset === undefined ? undefined : 'Double-click to put it back'}
      oninput={(e) => oninput(Number(e.currentTarget.value))}
      ondblclick={() => reset !== undefined && oninput(reset)}
    />
    <span class="num tnum">{shown}</span>
  </span>
</div>

<style>
  input {
    width: 130px;
  }
  .num {
    min-width: 38px;
    text-align: right;
    color: var(--label-2);
    font-size: 11px;
  }
</style>
