import assert from 'node:assert/strict';
import { test } from 'node:test';
import { defaultSort, nextSort, sortEntries } from '../src/sortEntries.ts';

const entry=(name,kind,size,modified)=>({name,path:`/fixture/${name}`,kind,size,modified,hidden:false});
const entries=[entry('file10.txt','file',10,100),entry('Folder2','folder',null,80),entry('file2.txt','file',2,null),entry('Folder10','folder',null,90),entry('link','link',null,null)];

test('sorts naturally, keeps folders first, and leaves the listing unchanged',()=>{
  assert.deepEqual(sortEntries(entries,defaultSort).map(item=>item.name),['Folder2','Folder10','file2.txt','file10.txt','link']);
  assert.deepEqual(entries.map(item=>item.name),['file10.txt','Folder2','file2.txt','Folder10','link']);
  assert.deepEqual(sortEntries(entries,{key:'name',direction:'descending'}).map(item=>item.name),['Folder10','Folder2','link','file10.txt','file2.txt']);
});

test('metadata sorts put missing values last in either direction',()=>{
  assert.deepEqual(sortEntries(entries,{key:'size',direction:'ascending'}).map(item=>item.name),['Folder2','Folder10','file2.txt','file10.txt','link']);
  assert.deepEqual(sortEntries(entries,{key:'modified',direction:'descending'}).map(item=>item.name),['Folder10','Folder2','file10.txt','file2.txt','link']);
});

test('column changes choose useful initial direction and a repeated click reverses it',()=>{
  assert.deepEqual(nextSort(defaultSort,'modified'),{key:'modified',direction:'descending'});
  assert.deepEqual(nextSort({key:'modified',direction:'descending'},'modified'),{key:'modified',direction:'ascending'});
});
