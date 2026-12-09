import { useEffect, useRef, useState } from 'preact/hooks';
import {
  type Availability,
  chromeAvailability,
  prepareChrome,
} from './chrome-decisions';

export function useLocalAI() {
  const [status, setStatus] = useState<Availability | 'checking' | 'error'>(
    'checking',
  );
  const [message, setMessage] = useState('');
  const [preparing, setPreparing] = useState(false);
  const controller = useRef<AbortController | undefined>(undefined);
  const generation = useRef(0);
  async function refresh() {
    const ticket = ++generation.current;
    try {
      const value = await chromeAvailability();
      if (ticket === generation.current) {
        setStatus(value);
        setMessage('');
      }
    } catch (error) {
      if (ticket === generation.current) {
        setStatus('error');
        setMessage(error instanceof Error ? error.message : String(error));
      }
    }
  }
  useEffect(() => {
    void refresh();
    const cancel = () => {
      generation.current++;
      controller.current?.abort();
      controller.current = undefined;
    };
    window.addEventListener('pagehide', cancel);
    return () => {
      cancel();
      window.removeEventListener('pagehide', cancel);
    };
  }, []);
  async function prepare() {
    const abort = new AbortController();
    controller.current?.abort();
    controller.current = abort;
    const ticket = ++generation.current;
    setPreparing(true);
    setMessage('Preparing on-device model…');
    try {
      await prepareChrome(abort.signal, (value) => {
        if (ticket === generation.current) {
          setMessage(value);
        }
      });
      if (ticket === generation.current) {
        await refresh();
      }
    } catch (error) {
      if (ticket === generation.current) {
        setStatus('error');
        setMessage(error instanceof Error ? error.message : String(error));
      }
    } finally {
      if (controller.current === abort) {
        setPreparing(false);
      }
    }
  }
  function cancel() {
    generation.current++;
    controller.current?.abort();
    controller.current = undefined;
    setPreparing(false);
    setMessage('');
    void refresh();
  }
  return {
    cancel,
    status,
    message,
    preparing,
    prepare,
    refresh,
    ready: status === 'available',
  };
}
