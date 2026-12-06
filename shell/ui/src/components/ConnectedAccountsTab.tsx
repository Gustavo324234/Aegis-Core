import React from 'react';
import { Proactive247SettingsCard } from './proactive/Proactive247SettingsCard';
import { OAuthProvidersSection } from './connected_accounts/OAuthProvidersSection';
import { WhatsAppBridgeSection } from './connected_accounts/WhatsAppBridgeSection';

const ConnectedAccountsTab: React.FC<{
  tenantId: string;
  sessionKey: string;
}> = ({ tenantId, sessionKey }) => (
  <div className="space-y-6">
    <OAuthProvidersSection tenantId={tenantId} sessionKey={sessionKey} />
    <WhatsAppBridgeSection tenantId={tenantId} sessionKey={sessionKey} />
    <Proactive247SettingsCard />
  </div>
);

export default ConnectedAccountsTab;
