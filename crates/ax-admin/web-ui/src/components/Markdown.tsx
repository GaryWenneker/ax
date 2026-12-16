import { memo, useMemo, type ReactNode } from 'react';
import { linkLabel } from '../linkModel';
import { parseMarkdown, type Block, type Inline } from '../markdownModel';
import Code from './Code';
import { ProseRefs } from '../projectRepo';

/** Turns `[[name]]` in the text into links. Keep the object stable between renders. */
export interface MarkdownLinks {
  /** The address a link target opens, or null when it names nothing. */
  hrefFor: (target: string) => string | null;
  /** Open links in a new tab, for text shown next to unsaved work. */
  newTab?: boolean;
}

function inline(parts: Inline[], links: MarkdownLinks | undefined): ReactNode {
  return parts.map((part, i) => {
    if (part.kind === 'link') {
      const href = links?.hrefFor(part.link.target) ?? null;
      const label = linkLabel(part.link);
      if (href === null) {
        return (
          <span key={i} className="md-link md-link--missing" title="No rule or skill with this name">
            {label}<span className="sr-only"> (no rule or skill with this name)</span>
          </span>
        );
      }
      return <a key={i} className="md-link" href={href} {...(links?.newTab ? { target: '_blank', rel: 'noopener' } : {})}>{label}</a>;
    }
    if (part.kind === 'url') return <a key={i} className="md-link" href={part.href} target="_blank" rel="noopener noreferrer">{part.text}</a>;
    if (part.kind === 'code') return <code key={i}>{part.text}</code>;
    if (part.kind === 'strong') return <strong key={i}>{part.inline ? inline(part.inline, links) : part.text}</strong>;
    // Pull requests and issues named in the text link to the project's forge.
    return <ProseRefs key={i} text={part.text} />;
  });
}

function BlockView({ block, links }: { block: Block; links: MarkdownLinks | undefined }) {
  switch (block.type) {
    case 'heading': {
      const Tag = block.level <= 1 ? 'h2' : block.level === 2 ? 'h3' : 'h4';
      return <Tag>{inline(block.inline, links)}</Tag>;
    }
    case 'code':
      return <Code tabIndex={0} text={block.text} language={block.language} />;
    case 'list': {
      const Tag = block.ordered ? 'ol' : 'ul';
      // fixed-list: the content of one document
      return <Tag>{block.items.map((item, j) => <li key={j}>{inline(item, links)}</li>)}</Tag>;
    }
    case 'table':
      return (
        <div className="admin-table-wrap" tabIndex={0}>
          <table className="admin-table">
            {/* fixed-list: the content of one document */}
            <thead><tr>{block.header.map((cell, j) => <th key={j} scope="col">{inline(cell, links)}</th>)}</tr></thead>
            <tbody>
              {/* fixed-list: the content of one document */}
              {block.rows.map((row, j) => (
                // fixed-list: the content of one document
                <tr key={j}>{row.map((cell, k) => <td key={k}>{inline(cell, links)}</td>)}</tr>
              ))}
            </tbody>
          </table>
        </div>
      );
    case 'text':
      return <p>{inline(block.inline, links)}</p>;
    default: {
      const unknown: never = block;
      return unknown;
    }
  }
}

/**
 * Renders tool text. Everything is a React text node; nothing is injected as
 * HTML. With `links`, `[[name]]` becomes a link to that rule or skill. With
 * `urls`, `[label](https://…)` and bare web addresses open in a new tab
 * (http, https and mailto only).
 */
function Markdown({ text, links, urls = false, className }: { text: string; links?: MarkdownLinks | undefined; urls?: boolean; className?: string }) {
  const blocks = useMemo(() => parseMarkdown(text, { wikilinks: links !== undefined, urls: urls && links === undefined }), [text, links !== undefined, urls]);
  return <div className={`admin-md${className ? ` ${className}` : ''}`}>{blocks.map((block, i) => <BlockView key={i} block={block} links={links} />)}</div>;
}

export default memo(Markdown);
