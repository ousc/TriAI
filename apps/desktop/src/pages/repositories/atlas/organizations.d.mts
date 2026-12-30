import type {AtlasLink,AtlasRepository} from '@/api/atlasData'

export type Organization={label:string;names:string[]}
export function organizations(repositories:readonly AtlasRepository[]):Organization[]
export function connectivity(groups:Organization[],links:readonly AtlasLink[]):(Organization&{sections:{names:string[]}[]})[]
