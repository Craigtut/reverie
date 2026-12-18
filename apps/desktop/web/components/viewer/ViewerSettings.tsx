import { DevicesPanel } from '../settings/DevicesPanel';
import { ViewerScreen } from './chrome';

export function ViewerSettings() {
  return (
    <ViewerScreen title="Settings">
      <DevicesPanel />
    </ViewerScreen>
  );
}
