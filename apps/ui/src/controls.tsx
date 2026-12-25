import { useId, type ReactNode } from "react";

interface CardProps {
  title?: string;
  children: ReactNode;
}

export function Card({ title, children }: CardProps) {
  if (!title) return <section className="card">{children}</section>;
  return (
    <section className="card-group" aria-label={title}>
      <h2 className="card-title">{title}</h2>
      <div className="card">{children}</div>
    </section>
  );
}

interface RowProps {
  label: string;
  hint?: string;
  icon?: ReactNode;
  stacked?: boolean;
  children: ReactNode;
}

export function Row({ label, hint, icon, stacked, children }: RowProps) {
  return (
    <div className={stacked ? "row row-stacked" : "row"}>
      {icon ? <span className="row-icon">{icon}</span> : null}
      <div className="row-text">
        <span className="row-label">{label}</span>
        {hint ? <span className="row-hint">{hint}</span> : null}
      </div>
      <div className="row-control">{children}</div>
    </div>
  );
}

interface SubRowProps extends Omit<RowProps, "icon"> {
  open: boolean;
  preview?: ReactNode;
}

export function SubRow({ open, preview, ...row }: SubRowProps) {
  return (
    <div className="row-sub" data-open={open} inert={!open}>
      <div className="row-sub-clip">
        {preview ? <div className="row-sub-preview">{preview}</div> : null}
        <Row {...row} />
      </div>
    </div>
  );
}

interface ToggleProps {
  checked: boolean | undefined;
  label: string;
  disabled?: boolean;
  onChange: (checked: boolean) => void;
}

export function Toggle({ checked, label, disabled = false, onChange }: ToggleProps) {
  const pending = checked === undefined;
  return (
    <button
      type="button"
      role={pending ? undefined : "switch"}
      aria-checked={checked}
      aria-label={label}
      aria-busy={pending || undefined}
      disabled={pending || disabled}
      className="toggle"
      onClick={() => {
        if (!pending && !disabled) onChange(!checked);
      }}
    >
      {pending ? (
        <span className="toggle-pending" aria-hidden="true">…</span>
      ) : (
        <span className="toggle-knob" />
      )}
    </button>
  );
}

interface SliderProps {
  value: number;
  min: number;
  max: number;
  label: string;
  unit?: string;
  disabled?: boolean;
  onChange: (value: number) => void;
}

const SLIDER_TICKS = Array.from({ length: 11 }, (_, index) => index);

export function Slider({ value, min, max, label, unit = "°C", disabled, onChange }: SliderProps) {
  const span = max - min;
  const ratio = span > 0 ? Math.min(1, Math.max(0, (value - min) / span)) : 0;
  const formatted = unit ? `${value} ${unit}` : String(value);
  const edge = ratio <= 0 ? "min" : ratio >= 1 ? "max" : undefined;
  return (
    <div className="slider">
      <div
        className="slider-track"
        data-edge={edge}
        style={{ "--ratio": ratio } as React.CSSProperties}
      >
        <span className="slider-fill" aria-hidden="true" />
        <span className="slider-ticks" aria-hidden="true">
          {SLIDER_TICKS.map((tick) => (
            <i key={tick} />
          ))}
        </span>
        <span className="slider-handle" aria-hidden="true" />
        <input
          type="range"
          aria-label={label}
          min={min}
          max={max}
          value={value}
          aria-valuetext={formatted}
          disabled={disabled}
          onChange={(event) => onChange(Number(event.target.value))}
        />
      </div>
      <output className="slider-value" aria-hidden="true">{formatted}</output>
    </div>
  );
}

interface SelectProps<T extends string> {
  value: T;
  label: string;
  options: readonly { value: T; label: string }[];
  onChange: (value: T) => void;
  disabled?: boolean;
  placeholder?: string;
}

export function Select<T extends string>({
  value,
  label,
  options,
  onChange,
  disabled,
  placeholder,
}: SelectProps<T>) {
  return (
    <span className="select-wrap">
      <select
        className="select-control"
        aria-label={label}
        value={value}
        disabled={disabled}
        onChange={(event) => onChange(event.target.value as T)}
      >
        {placeholder !== undefined ? (
          <option value="" disabled>
            {placeholder}
          </option>
        ) : null}
        {options.map((option) => (
          <option key={option.value} value={option.value}>
            {option.label}
          </option>
        ))}
      </select>
      <svg
        className="select-chevron"
        viewBox="0 0 16 16"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.6"
        aria-hidden="true"
      >
        <path d="m4 6 4 4 4-4" strokeLinecap="round" strokeLinejoin="round" />
      </svg>
    </span>
  );
}

interface SegmentedProps<T extends string> {
  value: T;
  label: string;
  options: readonly { value: T; label: string }[];
  onChange: (value: T) => void;
}

export function Segmented<T extends string>({
  value,
  label,
  options,
  onChange,
}: SegmentedProps<T>) {
  const name = useId();
  return (
    <div className="segmented" role="radiogroup" aria-label={label}>
      {options.map((option) => (
        <label key={option.value} className="segment">
          <input
            type="radio"
            className="sr-only"
            name={name}
            value={option.value}
            checked={option.value === value}
            onChange={() => onChange(option.value)}
          />
          <span>{option.label}</span>
        </label>
      ))}
    </div>
  );
}
