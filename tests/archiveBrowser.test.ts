import {expect,test} from "bun:test";
import {archiveSourcePath,isBrowsableDirectory,isBrowsableZip,isZipDirectory} from "../src/features/files/services/archiveBrowser";

test("ZIP containers are browsable files while ZIP-named directories and members retain their own behavior",()=>{
  const zip={kind:"file" as const,name:"CASE.ZIP",path:"D:/evidence/CASE.ZIP"};
  expect(isBrowsableZip(zip)).toBe(true);expect(isBrowsableDirectory(zip)).toBe(true);
  expect(isBrowsableZip({...zip,kind:"directory"})).toBe(false);
  const virtual=`zip://${Buffer.from(zip.path).toString("hex")}/revision/12/nested.zip`;
  expect(archiveSourcePath(virtual)).toBe(zip.path);
  expect(isBrowsableZip({...zip,path:virtual})).toBe(false);
  expect(isZipDirectory({...zip,path:virtual,kind:"directory"})).toBe(true);
  expect(archiveSourcePath("zip://invalid/path")).toBeNull();
  expect(archiveSourcePath(zip.path)).toBeNull();
});
