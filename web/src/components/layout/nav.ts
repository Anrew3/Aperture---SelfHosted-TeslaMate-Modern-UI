import { BatteryCharging, Gauge, Hexagon, MapPinned, Route, Settings, Sparkles } from 'lucide-react'

export const NAV = [
  { to: '/', label: 'Overview', short: 'Home', icon: Gauge },
  { to: '/drives', label: 'Drives', short: 'Drives', icon: Route },
  { to: '/charging', label: 'Charging', short: 'Charging', icon: BatteryCharging },
  { to: '/map', label: 'Map', short: 'Map', icon: Hexagon, also: ['/parking'] },
  { to: '/insights', label: 'Insights', short: 'Insights', icon: Sparkles },
  { to: '/geofences', label: 'Geofences', short: 'Places', icon: MapPinned },
  { to: '/settings', label: 'Settings', short: 'Settings', icon: Settings },
] as const
