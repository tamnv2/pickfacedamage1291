const RELEASE_METADATA_V1432 = Object.freeze({
  REPOSITORY: 'tamnv2/pickfacedamage1291',
  MAX_RELEASE_BYTES: 300 * 1024 * 1024,
  CACHE_KEY: 'PFD1291_STABLE_RELEASE_METADATA_V2',
  CACHE_SECONDS: 600
});
function validatedStableReleaseV1432_(body) {
  if (!body || body.draft === true || body.prerelease === true) throw new Error('Release không phải bản stable.');
  const tag=String(body.tag_name||'').trim();
  if(!/^v\d+\.\d+\.\d+$/.test(tag)) throw new Error('Tag stable không hợp lệ.');
  const assets=Array.isArray(body.assets)?body.assets:[];
  const asset=assets.find(item=>/win-x64/i.test(String(item?.name||''))&&/\.zip$/i.test(String(item?.name||'')));
  if(!asset)throw new Error('Release mới nhất chưa có gói Windows x64 ZIP.');
  const size=Number(asset.size||0),name=String(asset.name||'').trim(),url=String(asset.browser_download_url||'').trim();
  if(!Number.isSafeInteger(size)||size<=0||size>RELEASE_METADATA_V1432.MAX_RELEASE_BYTES)throw new Error('Kích thước release không hợp lệ.');
  const expected='https://github.com/'+RELEASE_METADATA_V1432.REPOSITORY+'/releases/download/'+tag+'/'+encodeURIComponent(name);
  if(url!==expected)throw new Error('URL release ngoài repository cố định.');
  const digest=String(asset.digest||'').trim();
  return {tag,html_url:'https://github.com/'+RELEASE_METADATA_V1432.REPOSITORY+'/releases/tag/'+tag,
    notes:String(body.body||'').slice(0,20000),asset_name:name,asset_url:url,digest:/^sha256:[0-9a-f]{64}$/i.test(digest)?digest:'',size,
    download_transport:'github_only',metadata_transport:'google_gateway',drive_mirror:false};
}
function releaseMetadataV1432_() {
  const cache=CacheService.getScriptCache();
  const cached=cache.get(RELEASE_METADATA_V1432.CACHE_KEY);
  if(cached){try{
    const j=JSON.parse(cached);
    if(/^v\d+\.\d+\.\d+$/.test(j.tag)&&j.download_transport==='github_only'&&j.drive_mirror===false&&j.asset_url==='https://github.com/'+RELEASE_METADATA_V1432.REPOSITORY+'/releases/download/'+j.tag+'/'+encodeURIComponent(j.asset_name)&&Number(j.size)>0)return j;
  }catch(_){}}
  const response=UrlFetchApp.fetch('https://api.github.com/repos/'+RELEASE_METADATA_V1432.REPOSITORY+'/releases/latest',{
    method:'get',headers:{Accept:'application/vnd.github+json','User-Agent':'PickfaceDamage1291-GoogleGateway-Metadata'},muteHttpExceptions:true
  });
  const code=response.getResponseCode();
  if(code!==200)throw new Error('Không đọc được GitHub Release từ Google Gateway (HTTP '+code+').');
  const result=validatedStableReleaseV1432_(JSON.parse(response.getContentText()||'{}'));
  try{cache.put(RELEASE_METADATA_V1432.CACHE_KEY,JSON.stringify(result),RELEASE_METADATA_V1432.CACHE_SECONDS);}catch(_){}
  return result;
}
