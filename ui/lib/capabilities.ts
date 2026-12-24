export type FeatureCapability = 'ready' | 'unsupported';

export interface SystemCapabilities {
  aura_mode: FeatureCapability;
  global_shortcut: FeatureCapability;
  manual_translation_in_settings: boolean;
  updater?: boolean;
  backup?: boolean;
  scoop?: boolean;
}
