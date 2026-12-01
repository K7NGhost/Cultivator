import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { indexedSourceLocations, sourceFileLocations } from "../src/features/files/services/sourceFileLocation";
import { OpenInFileTree } from "../src/features/files/components/OpenInFileTree";

const source={filePath:"D:\\Fixture\\phone case.zip",provenance:{archiveMember:"Phone/user/150/contacts #1.db",archivePath:"D:\\Fixture\\phone case.zip"}};
test("artifact rows navigate to individual archive members and deduplicate repeated provenance",()=>{
  const targets=sourceFileLocations({sources:[source,source,{...source,provenance:{...source.provenance,archiveMember:"Phone/user/0/contacts.db"}}]},"cache.json");
  expect(targets).toHaveLength(2);
  const params=new URLSearchParams(targets[0].url.split('?')[1]);
  expect(params.get('path')).toBe(source.filePath);
  expect(params.get('member')).toBe(source.provenance.archiveMember);
  expect(targets[1].member).toBe("Phone/user/0/contacts.db");
});
test("encoded source arrays and labeled indexed artifact bodies preserve source provenance",()=>{
  const body=JSON.stringify({sources:JSON.stringify([source])});
  expect(indexedSourceLocations({stage:"1",source:"cache.json",body:`Contacts\n${body}`})[0]).toEqual(sourceFileLocations({sources:[source]})[0]);
  expect(sourceFileLocations({source:{filePath:"/case/contacts.db"}})[0].path).toBe('/case/contacts.db');
});
test("file-content text is not interpreted as provenance and partial chunks keep their known source",()=>{
  const path="/case/a & b.txt";
  expect(indexedSourceLocations({stage:"2",source:path,body:JSON.stringify({sources:[source]})})[0].path).toBe(path);
  expect(indexedSourceLocations({stage:"1",source:path,body:'Contacts\n{"sources":['})[0].path).toBe(path);
  expect(sourceFileLocations(undefined,"D:/case.zip!/Phone/a.db")[0].member).toBe("Phone/a.db");
  expect(sourceFileLocations(undefined,"zip://abcd/12")[0].path).toBe("zip://abcd/12");
});
test("single-source actions use the file-tree route and absent sources have no action",()=>{
  const html=renderToStaticMarkup(<MemoryRouter><OpenInFileTree targets={sourceFileLocations(undefined,"/case/a & b.txt")} /></MemoryRouter>);
  expect(html).toContain('href="/files?path=');expect(html).toContain('Open in file tree');
  expect(renderToStaticMarkup(<OpenInFileTree targets={[]} />)).toBe('');
});
