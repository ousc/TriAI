import { selectChoice } from '@/components/ui/selectChoice'
import { afterEach, expect, test, vi } from 'vitest'
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { ServiceError } from '../../api/contracts'
import { BindingEditor, type BindingHost, type Configuration } from './BindingEditor'

afterEach(cleanup)
const refs = [
  {repository:'application',branch:'main',commit:'base'},
  {repository:'bus',branch:'main',commit:'before'},
  {repository:'bus',branch:'next',commit:'after'},
]
const initial:Configuration = {
  revision:'1',profile:'debug',profiles:['debug','release'],refs,
  mounts:[{...refs[0],slot:'root'},{...refs[1],slot:'current'},{...refs[1],slot:'compat'}],
}
function click(label:string) {fireEvent.click(screen.getByRole('button',{name:label}))}

test('a shared dependency can move independently; stale branches require explicit reconciliation', async () => {
  const moved = {...refs[2],commit:'moved'}
  const updated = {...initial,revision:'2',refs:[refs[0],refs[1],moved]}
  const save = vi.fn<BindingHost['save']>()
    .mockRejectedValueOnce(new ServiceError('STALE_PARENT'))
    .mockImplementationOnce(async request => ({...updated,mounts:request.mounts,revision:'3'}))
  const host:BindingHost = {
    read:vi.fn<BindingHost['read']>().mockResolvedValueOnce(initial).mockResolvedValueOnce(updated),
    save,
  }
  render(<BindingEditor host={host} workspace="w"/>)
  selectChoice(await screen.findByLabelText('current 分支'),'next')
  expect(screen.getByText('current · main before → next after')).toBeTruthy()
  click('核对变更')
  click('确认保存')
  expect((await screen.findByRole('alert')).textContent).toContain('分支或配置已变化，草稿已保留')
  expect((screen.getByLabelText('current 分支') as HTMLButtonElement).value).toBe('next')
  expect(save.mock.calls[0][0].mounts).toEqual([initial.mounts[0],{...refs[2],slot:'current'},initial.mounts[2]])
  click('刷新并保留草稿')
  await screen.findByText('current · main before → next moved')
  expect(save).toHaveBeenCalledTimes(1)
  click('核对变更')
  click('确认保存')
  await screen.findByText(/绑定已保存/)
  expect(save.mock.calls[1][0]).toEqual({workspace:'w',revision:'2',profile:'debug',
    mounts:[initial.mounts[0],{...moved,slot:'current'},initial.mounts[2]]})
})
