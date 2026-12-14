import { memo, useMemo } from 'react';
import { FOLD_LINES, parseTagged, type TaggedNode } from '../taggedTextModel';
import { XmlTag } from './Code';
import Markdown from './Markdown';

function Nodes({ nodes, urls }: { nodes: TaggedNode[]; urls: boolean }) {
  return (
    <>
      {/* fixed-list: the parts of one answer */}
      {nodes.map((node, i) => {
        if (node.kind === 'text') return <Markdown key={i} text={node.text} urls={urls} />;
        if (node.kind === 'tag') return <div key={i} className="tagged-line"><XmlTag tag={node.tag} closing={node.closing} /></div>;
        const body = <div className="tagged-body"><Nodes nodes={node.children} urls={urls} /></div>;
        const close = <div className="tagged-close"><XmlTag tag={node.tag} closing /></div>;
        if (node.lines < FOLD_LINES) {
          return (
            <section key={i} className="tagged-block" data-tag={node.tag.name}>
              <div className="tagged-head"><XmlTag tag={node.tag} /></div>
              {node.children.length > 0 && body}
              {close}
            </section>
          );
        }
        return (
          <details key={i} className="tagged-block tagged-block--fold" data-tag={node.tag.name} open>
            <summary className="tagged-head">
              <span className="codicon codicon-chevron-right tagged-chevron" aria-hidden="true" />
              <XmlTag tag={node.tag} />
              <span className="tagged-lines">{node.lines.toLocaleString('en-US')} lines</span>
            </summary>
            {body}
            {close}
          </details>
        );
      })}
    </>
  );
}

/**
 * Text that mixes Markdown with XML-like tag lines, such as a preflight answer:
 * each tag in colour, what a tag pair holds as one framed block under the tag
 * (folding when long), and the Markdown inside still rendered as Markdown.
 */
function TaggedText({ text = '', nodes, urls = false, className }: { text?: string; /** Already parsed: shown instead of `text`. */ nodes?: TaggedNode[]; urls?: boolean; className?: string }) {
  const parsed = useMemo(() => nodes ?? parseTagged(text), [nodes, text]);
  return <div className={`tagged-text${className ? ` ${className}` : ''}`}><Nodes nodes={parsed} urls={urls} /></div>;
}

export default memo(TaggedText);
