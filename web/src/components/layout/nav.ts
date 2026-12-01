import { BatteryCharging, DashboardSpeed, Hexagon, MapPin, PathArrow, Settings, Sparks } from 'iconoir-react'

export const NAV = [
  { to: '/', label: 'Overview', short: 'Home', icon: DashboardSpeed },
  { to: '/drives', label: 'Drives', short: 'Drives', icon: PathArrow },
  { to: '/charging', label: 'Charging', short: 'Charging', icon: BatteryCharging },
  { to: '/map', label: 'Map', short: 'Map', icon: Hexagon, also: ['/parking'] },
  { to: '/insights', label: 'Insights', short: 'Insights', icon: Sparks },
  { to: '/geofences', label: 'Geofences', short: 'Places', icon: MapPin },
  { to: '/settings', label: 'Settings', short: 'Settings', icon: Settings },
] as const
