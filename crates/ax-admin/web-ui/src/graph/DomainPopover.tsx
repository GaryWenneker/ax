import { forwardRef, useEffect } from 'react';
import type { DomainOverlayNode } from './domainLayout';
import KindGlyph from './KindGlyph';

const KIND_LABEL: Record<DomainOverlayNode['kind'], string> = {
  domain: 'Domain',
  flow: 'Flow · entry point',
  step: 'Step · called by the flow',
};

/** "run · sync.rs" names a flow by its file when two flows share a name. */
function symbolName(node: DomainOverlayNode): string {
  return node.name.split(' · ')[0] ?? node.name;
}

/**
 * Domain view: a small card beside the clicked node, instead of a panel that
 * covers the map. The graph view positions it (draw() keeps it pinned to the
 * node while the map pans or zooms); it closes on ×, Escape or a click on
 * empty canvas.
 */
const DomainPopover = forwardRef<
  HTMLDivElement,
  { node: DomainOverlayNode; onClose: () => void; onShowCode: (id: string, name: string) => void }
>(function DomainPopover({ node, onClose, onShowCode }, ref) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [onClose]);

  const code = node.codeNodeIds?.[0];
  return (
    <div
      ref={ref}
      className="graph-domain-pop"
      role="dialog"
      aria-label={node.name}
      style={{ visibility: 'hidden' }}
      onPointerDown={(e) => e.stopPropagation()}
      onWheel={(e) => e.stopPropagation()}
    >
      <div className="graph-domain-pop-head">
        <KindGlyph kind={node.kind} color="var(--accent-text, var(--accent))" />
        <span className="graph-domain-pop-title" title={node.name}>{node.name}</span>
        <button type="button" className="graph-domain-pop-close" onClick={onClose} aria-label="Close">×</button>
      </div>
      <div className="graph-domain-pop-kind">{KIND_LABEL[node.kind] ?? node.kind}</div>
      {node.summary && <div className="graph-domain-pop-summary">{node.summary}</div>}
      {code && (
        <button type="button" className="btn-secondary graph-domain-pop-action" onClick={() => onShowCode(code, symbolName(node))}>
          Show in Structure
        </button>
      )}
    </div>
  );
});

export default DomainPopover;
