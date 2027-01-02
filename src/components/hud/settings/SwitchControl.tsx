export interface SwitchControlProps {
  checked: boolean;
  label: string;
  onToggle: () => void;
}

export function SwitchControl({
  checked,
  label,
  onToggle,
}: SwitchControlProps) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      onClick={onToggle}
      className={`relative inline-flex h-[18px] w-[32px] shrink-0 cursor-pointer items-center rounded-full border transition-colors ${
        checked
          ? 'border-[var(--amber-border)] bg-[rgba(245,158,11,0.32)]'
          : 'border-[rgba(255,255,255,0.14)] bg-[rgba(255,255,255,0.08)]'
      }`}
    >
      <span
        aria-hidden="true"
        className={`inline-block h-[12px] w-[12px] rounded-full transition-transform ${
          checked
            ? 'translate-x-[16px] bg-[var(--amber)]'
            : 'translate-x-[2px] bg-[#94a3b8]'
        }`}
      />
    </button>
  );
}
