import type { ReactNode } from 'react';
import Dialog from './Dialog';

/**
 * A blade: the panel that slides in from the right to view, edit or create one
 * thing while the list stays in place. Focus stays inside, Escape and the
 * backdrop close it. Nothing is rendered while `open` is false.
 */
export default function Blade({ open, title, subtitle, onClose, children, footer, size = 'lg' }: {
  open: boolean;
  title: string;
  subtitle?: string | undefined;
  onClose: () => void;
  children: ReactNode;
  footer?: ReactNode;
  size?: 'md' | 'lg' | 'xl';
}) {
  if (!open) return null;
  return (
    <Dialog title={title} {...(subtitle ? { subtitle } : {})} onClose={onClose} footer={footer} size={size} variant="drawer">
      {children}
    </Dialog>
  );
}
