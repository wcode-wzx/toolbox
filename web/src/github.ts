import { host } from './api'

export const repository = 'wcode-wzx/toolbox'
export const author = repository.split('/')[0]
export const githubUrl = 'https://github.com/' + repository

export function openGithub(repo = repository, plugin?: string, tag?: string) {
  return host('open_github', { repository: repo, plugin, tag })
}
