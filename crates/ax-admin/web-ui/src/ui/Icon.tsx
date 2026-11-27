/** A codicon glyph (icons only; the codicon stylesheet is loaded in main.tsx). */
export default function Icon({ name, className = '', title }: { name: string; className?: string; title?: string }) {
  return (
    <i
      className={`codicon codicon-${name}${className ? ` ${className}` : ''}`}
      aria-hidden={title ? undefined : true}
      title={title}
    />
  );
}
