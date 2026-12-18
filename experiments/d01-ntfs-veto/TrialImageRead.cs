// Same two loader reports and held-file checks. No ETW or device calls.
// Enumerate the entire bounded document in managed code, not in a pipeline.
public sealed class TrialImageRead {
 public string Image;
 public int Events;
 public System.Collections.Generic.Dictionary<string,long> Loss =
    new System.Collections.Generic.Dictionary<string,long>(System.StringComparer.OrdinalIgnoreCase);
 static void Need(bool ok) {
  if(!ok) throw new System.IO.InvalidDataException("Missing, ambiguous, or lossy loader evidence");
 }
 static bool Eq(string a,string b){return string.Equals(a,b,System.StringComparison.OrdinalIgnoreCase);}
 static System.Xml.XmlElement Single(System.Xml.XmlElement e,string local) {
  System.Xml.XmlElement found=null;
  foreach(System.Xml.XmlNode child in e.ChildNodes) {
   var el=child as System.Xml.XmlElement;
   if(el!=null && el.LocalName==local){Need(found==null);found=el;}
  }
  Need(found!=null);
  return found;
 }
 // Walk this record without maintaining a live node list across the next records.
 static System.Collections.Generic.IEnumerable<System.Xml.XmlElement> Elements(System.Xml.XmlElement root) {
  System.Xml.XmlNode current=root.FirstChild;
  while(current!=null && current!=root) {
   var element=current as System.Xml.XmlElement;
   if(element!=null)yield return element;
   if(current.HasChildNodes){current=current.FirstChild;continue;}
   while(current!=root && current.NextSibling==null)current=current.ParentNode;
   if(current!=root)current=current.NextSibling;
  }
 }
 static bool Counter(string key){
  return Eq(key,"EventsLost")||Eq(key,"BuffersLost")||Eq(key,"LogBuffersLost")||Eq(key,"RealTimeBuffersLost");
 }
 public static TrialImageRead Inspect(string path,string filename){
  Need(Eq(filename,"D01Veto.sys") || Eq(filename,"D01Witness.sys") || Eq(filename,"p04-iscsi-lab.sys"));
  var cfg=new System.Xml.XmlReaderSettings();
  cfg.DtdProcessing=System.Xml.DtdProcessing.Prohibit;cfg.XmlResolver=null;
  cfg.MaxCharactersInDocument=24L*1024*1024;cfg.IgnoreWhitespace=true;
  var result=new TrialImageRead();
  using(var input=new System.IO.FileStream(path,System.IO.FileMode.Open,System.IO.FileAccess.Read,System.IO.FileShare.Read)) {
   Need(input.Length>0 && input.Length<=24L*1024*1024);
   using(var reader=System.Xml.XmlReader.Create(input,cfg)){
    reader.MoveToContent();
    Need(reader.LocalName=="Events" && reader.Depth==0 && !reader.IsEmptyElement);
    var xml=new System.Xml.XmlDocument();xml.XmlResolver=null;
    reader.Read();
    while(reader.MoveToContent()==System.Xml.XmlNodeType.Element){
     Need(reader.LocalName=="Event" && reader.Depth==1);
     var ev=(System.Xml.XmlElement)xml.ReadNode(reader);
     ++result.Events;
     var system=Single(ev,"System");
     var opcode=Single(system,"Opcode");
     bool load=opcode.InnerText=="10";
     foreach(System.Xml.XmlElement node in Elements(ev)){
      Need(node.LocalName!="Event");
      string key=node.LocalName;
      if(key=="Data" && node.HasAttribute("Name"))key=node.GetAttribute("Name");
      bool counter=Counter(key);
      if(!load && !counter)continue;
      bool leaf=true;
      foreach(System.Xml.XmlNode ch in node.ChildNodes)
       if(ch.NodeType==System.Xml.XmlNodeType.Element){leaf=false;break;}
      if(!leaf){Need(!counter);continue;}
      var text=node.InnerText.Trim();
      if(counter){
       long n;
       Need(long.TryParse(text,System.Globalization.NumberStyles.None,System.Globalization.CultureInfo.InvariantCulture,out n) && n==0);
       result.Loss[key]=n;
      }
      if(load && (Eq(text,filename) || text.EndsWith("\\"+filename,System.StringComparison.OrdinalIgnoreCase) ||
                  text.EndsWith("/"+filename,System.StringComparison.OrdinalIgnoreCase))){
       Need(result.Image==null && key=="FileName" && node.ParentNode.LocalName=="EventData" &&
            Eq(Single(system,"Provider").GetAttribute("Guid"),"{9e814aad-3204-11d2-9a82-006008a86939}"));
       result.Image=text;
      }
     }
    }
    Need(reader.NodeType==System.Xml.XmlNodeType.EndElement && reader.LocalName=="Events" && reader.Depth==0);
    while(reader.Read()) Need(reader.NodeType==System.Xml.XmlNodeType.Whitespace || reader.NodeType==System.Xml.XmlNodeType.Comment);
   }
  }
  Need(result.Image!=null && result.Loss.ContainsKey("EventsLost") &&
    (result.Loss.ContainsKey("BuffersLost")||result.Loss.ContainsKey("LogBuffersLost")));
  return result;
 }
}
