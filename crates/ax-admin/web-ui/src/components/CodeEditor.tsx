import { forwardRef, type TextareaHTMLAttributes } from 'react';
import Code from './Code';
import '../styles/code-editor.css';

interface Props extends Omit<TextareaHTMLAttributes<HTMLTextAreaElement>, 'value' | 'onChange' | 'children'> {
  value: string;
  onChange?: (value: string) => void;
  /** The language the text is coloured as; Markdown unless given. */
  language?: string;
}

/**
 * A text area whose text is shown in colour: the typed text lies, transparent,
 * over the same text coloured by Code. Both wrap the same way, so the caret
 * and the selection sit on the coloured letters. The box scrolls as a whole.
 */
const CodeEditor = forwardRef<HTMLTextAreaElement, Props>(function CodeEditor({ value, onChange, language = 'markdown', className, readOnly, ...rest }, ref) {
  return (
    <div className={`code-editor${readOnly ? ' is-readonly' : ''}${className ? ` ${className}` : ''}`}>
      <div className="code-editor-stack">
        {/* A trailing newline keeps the last, empty line as tall as the text area's. */}
        <Code text={`${value}\n`} language={language} className="code-editor-colour" aria-hidden="true" copy={false} />
        <textarea
          ref={ref}
          {...rest}
          readOnly={readOnly}
          className="code-editor-input"
          value={value}
          spellCheck={false}
          autoCapitalize="off"
          autoCorrect="off"
          onChange={(e) => onChange?.(e.target.value)}
        />
      </div>
    </div>
  );
});

export default CodeEditor;
