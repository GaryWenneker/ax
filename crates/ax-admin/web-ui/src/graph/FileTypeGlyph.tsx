import { badgeInk, type FileType } from './fileTypes';

/** A file type's page badge for the legend: the same folded page as the canvas node. */
export default function FileTypeGlyph({ type, size = 14 }: { type: FileType; size?: number }) {
  return (
    <svg className="graph-kind-glyph" width={size} height={size} viewBox="0 0 14 14" aria-hidden="true">
      <path d="M2.5 0.5H8.5L11.5 3.5V13.5H2.5Z" fill={type.color} />
      <path d="M8.5 0.5V3.5H11.5Z" fill="#000" fillOpacity={0.3} />
      <text
        x="7"
        y="9.6"
        textAnchor="middle"
        fontSize={type.label.length <= 2 ? 5 : 3.6}
        fontWeight={700}
        fontFamily="var(--font-mono)"
        fill={badgeInk(type.color)}
      >
        {type.label}
      </text>
    </svg>
  );
}
