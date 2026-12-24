/** The mark: a tilted bar with a blue dot above and an ink dot below. */
export function Mark({ size = 24 }: { readonly size?: number }) {
  return (
    <svg viewBox="0 0 64 64" width={size} height={size} aria-hidden="true">
      <path
        d="M11 39L53 27"
        fill="none"
        stroke="var(--ink)"
        strokeWidth="7"
        strokeLinecap="round"
      />
      <circle cx="47" cy="13" r="7" fill="var(--blue)" />
      <circle cx="32" cy="51" r="7" fill="var(--ink)" />
    </svg>
  );
}
