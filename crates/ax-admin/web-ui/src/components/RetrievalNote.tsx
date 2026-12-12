import type { Retrieval } from '../historyRetrieval';
import { retrievalNote } from '../historyRetrieval';
import Icon from '../ui/Icon';
import HoverCard from './answer/HoverCard';
import '../styles/retrieval.css';

/** "searched by meaning (multilingual-e5-small)" under an answer; the hover says how. */
export default function RetrievalNote({ retrieval }: { retrieval: Retrieval | null }) {
  if (!retrieval) return null;
  const { label, detail } = retrievalNote(retrieval);
  return (
    <p className="hint ga-retrieval" data-testid="retrieval-note">
      <HoverCard label="How ax searched" trigger={<span tabIndex={0} className="ga-retrieval-label"><Icon name={retrieval.mode === 'semantic' ? 'sparkle' : 'search'} /> {label}</span>} card={() => <span className="ga-retrieval-card">{detail}</span>} />
    </p>
  );
}
