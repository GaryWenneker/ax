import type { MouseEvent } from 'react';
import MDEditor from '@uiw/react-md-editor';

interface Props {
  value: string;
  className?: string;
  onClick?: (e: MouseEvent<HTMLDivElement>) => void;
}

export default function MarkdownPreview({ value, className = '', onClick }: Props) {
  return (
    <div className={`md-preview-wrap${className ? ` ${className}` : ''}`} data-color-mode="dark" onClick={onClick}>
      <MDEditor.Markdown source={value || '_No content._'} />
    </div>
  );
}
