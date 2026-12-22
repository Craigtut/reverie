import { useEffect, useState } from 'react';

// A dev-only DOM overlay that surfaces client runtime errors on top of the
// canvas, so a thrown error shows as readable text instead of a black screen.
// Listens for uncaught errors and unhandled promise rejections.
export function ErrorOverlay() {
  const [errors, setErrors] = useState<string[]>([]);

  useEffect(() => {
    const onError = (e: ErrorEvent) => {
      const where = e.filename ? ` (${e.filename.split('/').pop()}:${e.lineno})` : '';
      setErrors(prev => [...prev, `${e.message}${where}`]);
    };
    const onRejection = (e: PromiseRejectionEvent) => {
      const reason = e.reason;
      const msg =
        reason instanceof Error ? `${reason.message}\n${reason.stack ?? ''}` : String(reason);
      setErrors(prev => [...prev, `Unhandled rejection: ${msg}`]);
    };
    window.addEventListener('error', onError);
    window.addEventListener('unhandledrejection', onRejection);
    return () => {
      window.removeEventListener('error', onError);
      window.removeEventListener('unhandledrejection', onRejection);
    };
  }, []);

  if (errors.length === 0) return null;

  return (
    <pre
      style={{
        position: 'fixed',
        left: 12,
        bottom: 12,
        right: 12,
        zIndex: 99999,
        maxHeight: '50vh',
        overflow: 'auto',
        margin: 0,
        padding: '12px 14px',
        borderRadius: 10,
        background: 'rgba(40, 8, 6, 0.92)',
        border: '1px solid rgba(220, 120, 100, 0.5)',
        color: '#ffd9cf',
        font: '11px/1.5 ui-monospace, monospace',
        whiteSpace: 'pre-wrap',
      }}
    >
      {`⚠ ${errors.length} runtime error(s):\n\n` + errors.join('\n\n')}
    </pre>
  );
}
