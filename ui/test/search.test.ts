import { expect, test } from 'bun:test'
import { filterItems, subtitle } from '../src/list.ts'
import { fullHost } from '../src/pass/search.ts'
import type { Item, ItemRow } from '../src/pass.ts'

const login = (title: string, url: string, user = '', notes = ''): ItemRow => ({ id: title, item: {
  type: 'login', title, urls: [url], notes, created: 1, updated: 1,
  fields: user ? [{ id: '1', name: 'Username', kind: 'text', value: user }] : [] } as Item } as ItemRow)
const order = (rows: ItemRow[], q: string) => filterItems(rows, 'all', q).map((r) => r.id)

test('query param ranks below every host match', () => {
  const rows = [
    login('A shop', 'https://shop.io/login?continue=https://accounts.google.com'),
    login('Mail', 'https://accounts.google.com/signin', 'zed@x.io'),
    login('Work', 'https://accounts.google.com', 'me@x.io'),
    login('Note holder', 'https://other.io', '', 'see google'),
  ]
  expect(order(rows, 'google')).toEqual(['Mail', 'Work', 'A shop', 'Note holder'])
})
test('title, host and username share the top tier', () => {
  const rows = [login('Z', 'https://a.io/google'), login('B', 'https://b.io', 'google@x.io'), login('Google', 'https://c.io'), login('C', 'https://google.com')]
  expect(order(rows, 'google')).toEqual(['B', 'C', 'Google', 'Z'])
})
test('host includes the port', () => {
  expect(fullHost('http://LocalHost:3001/x?y=1')).toBe('localhost:3001')
  const rows = [login('p', 'http://other.io/localhost:3001'), login('dev', 'http://localhost:3001/app')]
  expect(order(rows, 'localhost:3001')).toEqual(['dev', 'p'])
})
test('subtitle: username, else host', () => {
  expect(subtitle(login('a', 'https://www.x.io:8080/p?q=1', 'me@x.io').item)).toBe('me@x.io')
  expect(subtitle(login('a', 'https://www.x.io:8080/p?q=1').item)).toBe('www.x.io:8080')
})
