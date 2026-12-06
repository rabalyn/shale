//! A small made-up mail store for screenshots (`--screenshot out.png --view mail`), like the
//! demo vault: no server and no real mail are involved.

use crate::mail::compose::{build, new_draft, BuildOptions};
use crate::mail::db::{FolderRow, Op};
use crate::mail::outbox::{Outbox, Outcome};
use crate::mail::store::MailStore;
use std::path::Path;

/// The account id of the demo.
pub const ACCOUNT: &str = "demo";

fn eml(from: &str, subject: &str, day: u32, body: &str, attachment: bool) -> Vec<u8> {
    let head = format!("From: {from}\r\nTo: Ada Example <ada@example.com>\r\nSubject: {subject}\r\nDate: {day:02} Nov 2026 09:{:02}:00 +0100\r\nMessage-ID: <demo-{day}-{}@example.com>\r\nMIME-Version: 1.0\r\n", day * 3 % 60, subject.len());
    if attachment {
        format!("{head}Content-Type: multipart/mixed; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n--b1\r\nContent-Type: application/pdf; name=\"floor-plan.pdf\"\r\nContent-Disposition: attachment; filename=\"floor-plan.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\nSGVsbG8gUERG\r\n--b1--\r\n").into_bytes()
    } else {
        format!("{head}Content-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n").into_bytes()
    }
}

/// A made-up sound for the demo mail: 1.5 seconds of a fading tone, 8 kHz mono 8-bit WAV.
const VOICE_NOTE_WAV_BASE64: &str = "UklGRgQvAABXQVZFZm10IBAAAAABAAEAQB8AAEAfAAABAAgAZGF0YeAuAACAjZmip6ejmo6Bc2de\r\nWVhcZHB9i5ehpqeknJCDdmlfWVhbYm17iJWfpaelnZOGeGthWlhaYWt4hpOdpaeln5WIe21jW1hZ\r\nX2l2g5Cco6emoJeLfXBkXFhZXmdzgY6aoqemopmNf3JmXVlYXWVxfoyYoaano5uPgnRoX1lYXGRv\r\nfImWoKWnpJyRhHdqYFpYW2JseYeUnqWnpZ6Uh3lsYltYWmBqd4SRnKSnpZ+WiXxvZFxYWV9odYKP\r\nmqOnpqGYjH5xZV1ZWV5mcoCNmaGmpqKZjoFzZ15ZWVxlcH2Kl6Cmp6ObkIN2aWBaWFxjbnuIlZ6l\r\np6SdkoZ4bGFbWFthbHiGkp2kp6WelIh7bmNcWFpganaDkJujpqWglop9cGVdWVlfaHOBjpmipqah\r\nmI2AcmdeWVldZnF+jJegpqaimo+CdWlfWllcZG98iZWfpaajnJGEd2thW1lbYm15h5OdpKaknZOH\r\neW1iW1lbYWt3hJGco6aln5WJfG9kXFlaX2l1go+aoqaloJeLfnFmXllaXmdygI2YoaWmoZmOgXRo\r\nX1pZXWVwfYqWn6WmopuQg3ZqYFpZXGNue4iUnqSmo5yShnhsYltZW2JseIaSnKOmpJ6UiHtuY1xZ\r\nW2BqdoOQm6KmpZ+Win1wZV1ZWl9odIGOmaGlpaGYjH9zZ19aWl5mcX6Ll6ClpaKaj4J1aWBaWV1k\r\nb3yJlZ6kpqObkYR3a2FbWVxjbXqHk52jpqOdk4d6bWNcWVtha3eEkZuipqSelYl8b2VdWltgaXWC\r\nj5qhpaWgl4t+cmZeWlpfZ3N/jJigpaWhmY2BdGhfWlpeZnB9ipafpKWimpCDdmphW1pdZG57iJSd\r\npKWjnJKFeGxiXFpcYmx4hZKco6WjnZSIe25kXVpbYWp2g5CaoqWkn5aKfXFmXlpbYGh0gY2YoaWl\r\noJiMf3NnX1taX2dyfouXn6SloZmOgnVpYFtaXWVvfImVnqSlopuRhHdrYlxaXWNteoeTnKOlo5yT\r\nh3ptY11aXGJrd4SRm6Klo56ViXxwZV5aW2FqdYKOmaGlpJ+Wi35yZ19bW19oc4CMl6CkpKCYjYF0\r\naWBbW15mcX2KlZ6kpaGaj4N2a2FcWl1kb3uIk52jpaKbkYV5bWNdWl1jbXmFkZuipaOdk4h7b2Rd\r\nWlxha3aDj5qhpKOelYp9cWZeW1tgaXSBjZigpKSfl4x/c2hgW1tfZ3J+i5afpKSgmY6CdWphXFte\r\nZXB8iZSdo6ShmpCEd2xiXFtdZG56hpKcoqSinJKGem5kXVtdYmx3hJCaoaSjnZSJfHBmXltcYWp1\r\ngo6ZoKSjnpaLfnJnX1tbYGhzgIyXn6SkoJiNgXRpYVxbX2ZxfYqVnqOkoZmPg3ZrYlxbXmVve4eT\r\nnKKkoZuRhXltY11bXWNteYWRm6GkopyTh3tvZV5bXWJrdoOPmaCko56Vin1xZ19bXGFpdIGNmJ+j\r\no5+XjH9zaGBcXGBncn6Llp6jpKCYjoJ1amJcW19mcHyJlJ2ipKGakIR4bGNdW15kbnqGkpuipKKb\r\nkoZ6bmReW11jbHiEkJqhpKKdlIh8cGZfXF1ianWCjpigo6Oelot+cmhgXFxhaXN/jJaeo6Ofl42B\r\ndGlhXFxfZ3F9ipWdoqOgmY+Dd2tiXVxfZW97h5OcoqOhmpGFeW1kXlxeZG15hZGaoaOinJOHe29l\r\nX1xdY2t3g4+ZoKOinZWJfXFnYFxdYWp0gY2Xn6OjnpaMgHNpYVxcYGhyfouVnqKjn5iOgnZrYl1c\r\nX2ZwfIiTnKKjoJmQhHhsY15cXmVueoaSm6GjoZuShnpuZV9cXmNseISQmaCjopyTiHxwZl9cXWJr\r\ndoKOmJ+jop2Vin5yaGFdXWFpdICLlp6iop6XjIF1amJdXGBncX2JlJ2io5+Yj4N3bGNeXF9mcHuH\r\nkpuho6CakIV5bmReXF5kbnmFkJqgo6Gbkod7cGZfXF5jbHeDjpifoqGdlIl9cmhgXV1ianWBjJee\r\noqKelot/dGlhXV1haHN+ipWdoqKfl42CdmtjXl1gZ3F8iJOcoaKgmY+EeG1kXl1fZW96hpGaoKKg\r\nmpGGem9lX11eZG14hI+Zn6KhnJOIfHFnYF1eY2t2go2XnqKhnZWKfnNpYV1dYml0gIuWnaKinpaM\r\ngXVqYl5dYWhyfYmUnKGin5iOg3dsZF5dYGZwe4eSm6CioJmQhXluZV9dX2VueYWQmaCioJuSh3tw\r\nZmBdXmRsd4OOmJ+ioZyUiX1yaGFdXmJqdYGMlp6hoZ2Vi390amJeXmFpc36KlZyhop6XjYJ2a2Ne\r\nXWFncXyIk5ugop+Yj4R4bWRfXWBmb3qGkZqgoqCakYZ6b2ZgXV9lbXiEj5ifoqCbk4h8cWdhXl5j\r\na3aCjZeeoaGclIp+c2liXl5ianSAi5WdoaGdloyBdWtjXl5haHJ9iZOcoKGel46Dd2xkX15gZ3B7\r\nh5KaoKGfmZCFeW5lYF5gZW55hZCZn6GgmpKHe3BnYV5fZG13g46XnqGgm5OJfXJoYV5fY2t1gYyW\r\nnaGhnJWLf3RqY15eYmlzfoqUnKChnZeNgnZsZF9eYWhxfIiSm6ChnpiPhHhuZWBeYGZveoaRmZ+h\r\nn5mRhnpvZmBeYGVueISPmJ6hoJuSiHxxaGFeX2RsdoKNlp2hoJyUin5zaWJfX2NqdICLlZygoJ2W\r\njIF1a2NfXmJpcn2Jk5ugoZ6XjoN3bWVgXmFncHuHkZqfoZ6Yj4V5b2ZgXmBmb3mFj5ieoZ+akYd7\r\ncGdhXmBlbXeDjpedoKCbk4l9cmliX19ka3WBjJWcoKCclYt/dGpjX19janN+ipSboKCdlo2Cdmxk\r\nYF9iaHF8iJKan6Cel46EeG5mYF9hZ3B6hpCZnqCemZCGenBnYV9gZm54hI6XnqCfmpKIfHJoYl9g\r\nZGx2goyWnaCfm5SKfnNqY19fY2t0gIuUnKCgnJWMgXVsZGBfYmlzfYmTmp+gnZeNg3dtZWBfYmhx\r\ne4eRmZ6gnpiPhXlvZmFfYWZveYWPmJ6gnpmRh3txaGJfYGVtd4ONlp2gn5qTiX1zaWNfYGRsdYGL\r\nlZyfn5uUin91a2RgYGNqdH6Jk5ufoJyWjIJ2bWVgX2JpcnyIkpqeoJ2XjoR4bmZhX2JncHqGkJie\r\noJ6YkIZ6cGdiX2FmbniEjpedoJ6Zkod8cmliYGBlbXeCjJWcn5+bk4l+dGpjYGBka3V/ipSbn5+c\r\nlYuBdmxlYGBjanN9iJKanp+clo2DeG5mYWBiaHF8hpGZnp+dl4+Eem9nYmBiZ296hI+XnZ+emZGG\r\nfHFoYmBhZm54go2WnJ+empKIfnNqY2BhZWx2gIuUm5+fm5SKf3VrZGBgZGt0f4mTmp6fnJWMgXdt\r\nZWFgY2lyfYeRmZ6fnJeOg3lvZ2JgYmhwe4WQmJ2fnZiQhXtwaGJgYmdveYOOlpyfnpmRh31yaWNg\r\nYWZtd4GMlZufnpqTiX90a2RhYWVsdX+Kk5qenpuUi4B2bGVhYGRqc36Ikpmen5yWjYJ4bmZiYGNp\r\ncXyGkJidn52Xj4R6cGdiYGJncHqEj5ecn52YkIZ8cWljYGJmbniCjZWcnp6Zkoh+c2pkYWFlbHaA\r\ni5Sbnp6ak4qAdWxlYWFka3R/iZKanp6blYyBd21mYmFkanJ9h5GYnZ6clo6DeW9nYmFjaHF7hY+X\r\nnZ6dl4+Fe3FoY2FiZ295g42WnJ6dmJGHfXJqZGFiZm13gYyVm56dmZKJf3RrZWFhZWx1gIqTmp6e\r\nmpSLgHZtZmJhZGtzfoiRmZ2em5WNgnhuZ2JhY2lyfIaQmJ2enJaOhHpwaGNhY2hweoSOlpyenJiQ\r\nhnxyaWRhYmdueIKMlZuenZmRiH5za2RhYmZtdoCLlJqdnZqTioB1bGViYmVrdH+JkpmdnpqUjIF3\r\nbmZiYWRqc32HkJidnpuWjYN5b2hjYWNpcXuFj5ecnpyXj4V7cWljYWNob3mDjZWbnpyYkId9c2pk\r\nYmJnbneBi5SanZ2Zkol/dGxlYmJmbHWAipOZnZ2ak4uAdm1mYmJla3R+iJGYnJ2blYyCeG9nY2Jk\r\nanJ8hpCXnJ2blo6EenBpY2JjaXB6hI6Wm52cl4+GfHJqZGJjZ294goyVmp2cmJGIfnRrZWJjZm12\r\ngIqTmp2dmZKKf3VtZmJiZmx1f4mSmZydmpSLgXduZ2NiZWtzfYeQl5ydm5WNg3lwaGNiZGlxe4WP\r\nlpudm5aPhXtxaWRiY2hweYONlZudnJeQh31za2ViY2dud4GLlJqdnJiSiX91bGZjY2ZtdoCJkpmc\r\nnJmTioB2bmdjYmVrdH6IkZicnZqUjIJ4b2hjYmVqcnyGj5ebnZuVjoR6cWlkYmRpcXqEjpWbnZuX\r\nj4Z8cmplYmRob3iCjJSanJyYkYh+dGxmY2NnbneAipOZnJyYkol/dm1nY2NmbHV/iJGYnJyZk4uB\r\nd25oY2Nla3N9h5CXm5yalY2DeXBpZGNlanJ7hY6Wm5yblo6Fe3JqZWNkaXB5g42Umpybl5CHfXNr\r\nZWNkaG93gYuTmZycmJGIf3VtZmNjZ212gImSmJycmZKKgHduZ2RjZmx0foeQl5ucmZSMgnhvaGRj\r\nZWtzfIaPlpucmpWNhHpxamVjZWpxeoSNlZqcm5aPhnxza2VjZGhweIKMlJmcm5eQh350bGZjZGhu\r\nd4CKkpicm5iSiYB2bWdkZGdtdX+IkZebnJmTi4F4b2hkY2Zsc32Hj5abnJmUjIN5cGllY2VqcnuF\r\njpWanJqVjoV7cmplY2VpcHmDjJSZnJqWj4Z9dGxmZGRob3iBi5OYm5uXkYh/dW1nZGRnbnaAiZGY\r\nm5uYkoqAd25oZGRnbHR+h5CXm5uZk4uCeXBpZWRma3N8ho6WmpuZlI2EenFqZWRlanF6hI2UmZua\r\nlY6GfHNrZmRlaXB5gouTmZualpCHfnRtZ2RkaG93gIqSmJubl5GJf3ZuaGRkZ211f4iQl5qbmJKK\r\ngXhvaWVkZ2x0fYaPlpqbmZSMg3lxamVkZmtye4WOlZmbmZWNhXtya2ZkZWpxeoOMlJmbmpaPhn10\r\nbGdkZWlveIGKkpibmpeQiH91bWhkZWhudoCJkZeampeSioB3b2hlZGdtdX6HkJaam5iTi4J5cGll\r\nZGdsc3yFjpWZm5mUjYR6cmtmZGZrcnqEjZSZm5mVjoV8c2xnZGVqcHmCi5OYmpqWj4d+dW1nZWVp\r\nb3eAiZGXmpqXkYl/dm5oZWVobnZ/iJCWmpqYkoqBeHBpZWVnbHR9ho+VmZqYk4yDenFqZmVna3N7\r\nhY2UmZqZlI2Fe3NrZ2VmanF6g4yTmJqZlY+GfXRtZ2VmaXB4gYqSl5qalpCIf3ZuaGVlaW52gImQ\r\nlpqal5GJgHdvaWZlaG11foePlZmamJKLgnlxamZlZ2xzfIWOlJmamJOMhHtya2dlZ2tye4SMk5ia\r\nmZSOhXxzbGdlZmpxeYKLkpeamZWPh351bWhlZmlvd4CJkZeamZaQiH93b2lmZmhudn+IkJaZmpeR\r\nioF4cGpmZWhtdH2GjpWZmpiTi4N6cWtnZWdsc3uEjZSYmpiUjYR7c2xnZWdrcnqDi5OXmpmVjoZ9\r\ndG1oZmZqcHiBipGXmZmVj4h/dm5pZmZpb3eAiJCWmZmWkYmAd3BqZmZobnV+h4+VmZmXkouCeXFr\r\nZ2ZobXR8hY2UmJmYk4yEe3JsZ2ZnbHJ7hIyTl5mYlI2FfHRtaGZna3F5goqSl5mYlY+HfnVuaWZm\r\nanB4gImQlpmZlpCIf3dvaWZmaW92f4ePlZmZlpGKgXhwamdmaG11fYaOlJiZl5KLg3pya2dmaGxz\r\nfISMk5eZl5OMhHxzbGhmZ2tyeoOLkpeZmJSOhn11bmlmZ2pxeIGKkZaZmJWPh392b2lmZ2pvd4CI\r\nkJWYmZaQiYB4cGpnZmludX6HjpSYmZaRioJ5cWtnZmhtdHyFjZOXmZeSjIN7c2xoZmhsc3uDjJKX\r\nmZeTjYV8dG1oZmdrcXmCipGWmJiUjoZ+dm5pZ2dqcHiAiZCVmJiVj4h/d3BqZ2dqb3Z/h4+VmJiW\r\nkYmBeXFrZ2dpbnV9ho2Ul5iWkouDenJsaGdobXR8hIyTl5iXk4yEfHRtaGdobHJ6g4uSlpiXlI2G\r\nfXVuaWdoa3F5gYmQlpiYlI+Hf3ZvamdnanB3gIiPlZiYlZCJgHhwa2dnam92foaOlJeYlpGKgnly\r\nbGhnaW50fIWNk5eYlpKLg3tzbWhnaG1ze4OLkpaYl5ONhXx0bmlnaGxyeYKKkZaYl5SOhn52b2pn\r\naGtxeICIkJWYl5SPiIB3cGtoZ2pvd3+HjpSXmJWQiYF5cWtoZ2pudX2GjZOXmJaRioN6c2xoZ2lt\r\ndHyEjJKWmJaSjIR8dG1pZ2lsc3qDipGWmJeTjYV9dW5qaGhscXmBiZCVl5eUjod/d3BqaGhrcHd/\r\niI+Ul5eVj4iAeHFraGhqb3Z+ho6Tl5eVkIqCenJsaWhqbnV9hYySlpeWkYuDe3NtaWhpbXN7g4uR\r\nlpeWkoyFfXVuamhpbHJ6goqQlZeWk42GfnZvamhoa3F4gIiPlJeXlI+IgHdwa2hoa3B3f4eOk5eX\r\nlZCJgXlybGloam91fYWNk5aXlZGKgnpzbWloam50fISLkpaXlpKLhHx0bmpoaW1zeoKKkZWXlpKN\r\nhX12b2poaWxyeYGJkJSXlpOOh393cGtoaWtxeICHjpSWl5SPiIB4cWxpaGtwdn6GjZOWl5WQiYJ6\r\ncm1paGpvdX2FjJKWl5WRi4N7dG5qaGpudHuDi5GVl5aSjIV9dW9qaGltc3qCiZCUlpaTjYZ+dnBr\r\naWlscXiAiI+UlpaTjoeAeHFsaWlrcHd/h46TlpaUj4mBeXJtaWlrb3Z9hYySlZaVkIqCe3Ntamlq\r\nbnR8hIuRlZaVkYuEfHVuamlqbXN7goqQlJaVkoyFfXZva2lpbXJ5gYmPlJaWk42Hf3dwbGlpbHF4\r\nf4eOk5aWk46IgHlybGlpa3B3foaNkpWWlI+JgnpzbWppa291fYSMkZWWlJCKg3t0bmppam50e4OK\r\nkJSWlZGMhH11b2tpam1zeoKJj5SWlZKNhn53cGxpam1yeYCIjpOWlZOOh4B4cWxqaWxxd3+GjZKV\r\nlpOPiIF5cm1qaWtwdn2FjJGVlpSQioJ7dG5qaWtvdXyEi5GUlpSRi4R8dW9raWpudHuCipCUlpWR\r\njIV9dnBsamptc3mBiI+TlZWSjYZ/d3FsamptcXh/h46SlZWTjoiAeXJtampscHd+hoySlZWTj4mC\r\nenNuamprcHZ9hIuRlJWUkIqDe3Rva2prb3R7g4qQlJWUkYuEfXZwbGprbnN6gomPk5WVkYyGfndx\r\nbGpqbXJ5gIeOk5WVko2Hf3hybWpqbXF4f4aNkpWVk46IgXlzbmtqbHB2fYWMkZSVk4+Jgnt0bmtq\r\na291fISKkJSVlJCKhHx1b2xqa290e4KJj5OVlJGMhX12cGxqa25zeoGIjpOVlJKNhn94cW1qa21y\r\neICHjZKUlZKOh4B5cm5ram1xd36FjJGUlZOPiYF6dG5ramxwdn2Ei5CUlZOPioN8dW9samxvdXyD\r\nio+TlZSQi4R9dnBsamtudHqBiI6TlJSRjIV+d3Fta2tuc3mAh42SlJSSjYeAeHJta2ttcnh/hoyR\r\nlJSSjoiBenNua2ttcXd+hYuQlJSTj4mCe3RvbGtscHV8g4qQk5STkIqDfHVwbGtsb3R7gomPk5ST\r\nkIuFfndxbWtrbnN6gYiOkpSUkYyGf3hybWtrbnJ4f4aNkZSUko2HgHlzbmtrbXF3foWMkZOUko6I\r\ngXp0b2xrbXF2fYSLkJOUk4+Jg3x1cGxrbHB1fIOJj5OUk5CKhH12cW1rbG90eoGIjpKUk5CLhX53\r\ncm1rbG5zeYCHjZGUk5GMhn95c25sa25yeH+GjJGTlJKNiIF6dG9sa21xd36Fi5CTlJKOiYJ7dXBs\r\na21wdnyDio+SlJKPioN8dnBta2xwdXuCiY6SlJOQi4R+d3FtbGxvdHqBh42Rk5OQjIZ/eHJubGxu\r\nc3mAhoyRk5ORjYeAeXNvbGxucnh+hYuQk5OSjoiBe3RvbGxtcXZ9hIqPkpOSjomDfHVwbWxtcHV8\r\ng4mOkpOSj4qEfXdxbWxtcHR7gYiNkZOTkIuFfnhybmxsb3N5gIeNkZOTkIyGgHlzb2xsbnN4f4aM\r\nkJOTkY2HgXp0b21sbnJ3foSKj5KTkY6Ignt1cG1sbXF2fIOJj5KTko+Jg3x2cW1sbXB1e4KIjpGT\r\nko+KhH53cm5sbW90eoGHjZGTkpCLhX94c29sbG9zeYCGjJCSk5CMh4B6dG9tbG5yeH6Fi4+Sk5GN\r\niIF7dXBtbG5xd32Eio+Sk5GOiYN8dnFtbG1xdnyCiY6Rk5KPioR9d3JubG1wdXuBiI2RkpKPi4V+\r\neHJvbW1vdHqAh4yQkpKQjIZ/eXNvbW1vc3l/hYuQkpKQjIeBenRwbW1ucnd+hIqPkpKRjYiCe3Vx\r\nbm1ucXZ9g4mOkZKRjomDfXZxbm1ucXV7goiNkZKSj4qEfnhyb21tcHR6gYeMkJKSj4uFf3lzb21t\r\nb3R5gIaLkJKSkIyGgHp0cG1tb3N4foWKj5KSkI2HgXt1cG5tbnJ3fYSJjpGSkY2Ignx2cW5tbnF2\r\nfIKIjZGSkY6JhH13cm9tbnF1e4GHjZCSkY+KhX54c29tbnB0eoCGjJCSko+Lhn95dHBubW9zeX+F\r\ni4+RkpCMh4F6dXBubW9zeH6Eio6RkpCNiIJ8dnFubW9yd32DiY6RkpGNiYN9d3JvbW5xdnyCiI2Q\r\nkpGOioR+eHNvbm5xdXqBh4yQkZGPi4V/eXRwbm5wdHmAhouPkZGPi4aAenRwbm5wc3h+hYqOkZGQ\r\njIeBe3Vxbm5vcnd9g4mOkJGQjYiCfHZyb25vcnZ8goiNkJGQjomDfXdzb25ucXZ7gYeMkJGRjoqE\r\nfnhzcG5ucXV6gIaLj5GRj4uFf3p0cG5ucHR5f4WKjpGRj4yGgXt1cW5ucHN4foSJjpCRkIyHgnx2\r\ncm9ub3J3fYOIjZCRkI2Ig313cm9ub3J2fIKHjJCRkI6JhH54c3Bub3F1e4GGi4+RkI6KhX95dHBu\r\nbnF0eoCFi46RkY+LhoB6dXFvbnB0eX6Eio6QkY+Mh4F7dnJvbnBzeH2DiY2QkY+MiIJ8d3Jvbm9y\r\nd3yCiIyPkZCNiYN9eHNwbm9ydnuBh4yPkZCOioR+eXRwb29xdXqAhouOkJCOioV/enVxb29xdHl/\r\nhYqOkJCPi4aBe3Zxb29wdHh+hImNkJCPjIeCfHZyb29wc3d9g4iMj5CPjIiDfXdzcG9wcnd8goeM\r\nj5CQjYmEfnh0cG9vcnZ7gYaLjpCQjoqFf3l0cW9vcXV6f4WKjpCQjouGgHp1cW9vcXR5foSJjZCQ\r\nj4uHgXt2cnBvcHN4fYOIjY+Qj4yHgnx3c3BvcHN3fIKHjI+Qj42Ig314dHBvcHJ2e4GGi46Qj42J\r\nhH55dHFvcHJ1eoCGio6QkI6KhX96dXFvb3F1eX+FiY2PkI6LhoF7dnJwb3F0eX6EiY2PkI6Lh4J8\r\nd3Nwb3BzeH2DiIyPkI+MiIN9eHNwb3Bzd3yCh4uOkI+NiYR+eXRxb3BydnuBhoqOj4+NiYR/enVx\r\ncHBydXqAhYqNj4+OioWAe3ZycHBxdXl+hImNj4+Oi4aBfHdzcHBxdHh+g4iMj4+Oi4eCfXdzcXBx\r\nc3d9goeLjo+PjIiDfnh0cXBwc3d8gYaLjo+PjYmEf3l1cXBwcnZ7gIWKjY+PjYmFf3p2cnBwcnV6\r\nf4SJjY+PjYqGgHt2c3BwcXR5foOIjI6PjouHgXx3c3FwcXR4fYKHi46PjouHgn14dHFwcXN3fIGH\r\ni46PjoyIg355dXJwcXN2e4CGio2Pj4yJhH96dXJwcHJ2eoCFiY2Pj42KhYB7dnNxcHJ1eX+EiIyO\r\nj42KhoF8d3NxcHJ0eX6DiIyOj46Lh4J9eHRxcHF0eH2Ch4uOj46LiIN+eXRycHFzd3yBhoqNj46M\r\niIR/enVycXFzdnuAhYmNjo6MiYV/enZzcXFydnp/hImMjo6NioWAe3dzcXFydXl+g4iMjo6NioaB\r\nfHh0cXFydHh9goeLjY6Ni4eCfXh0cnFxdHh8gYaKjY6Oi4iDfnl1cnFxc3d7gIWKjY6OjImEf3p2\r\nc3Fxc3Z7gISJjI6OjImFgHt3c3FxcnV6f4SIjI6OjYqGgXx3dHJxcnV5foOHi42OjYqGgn14dHJx\r\ncnR4fYKGio2OjYuHg355dXJxcnR3fIGGio2OjYuIhH96dnNxcXN3e4CFiYyOjoyJhH97dnNxcXN2\r\nen+EiIyNjoyJhYB8d3RycXN1eX6DiIuNjo2KhoF8eHRycXJ1eX2Ch4qNjo2Kh4J9eXVycXJ0eHyB\r\nhoqMjo2Lh4N+enZzcXJ0d3yAhYmMjY2LiIR/enZzcnJzd3uAhIiMjY2MiYWAe3d0cnJzdnp/g4iL\r\njY2MiYWBfHh0cnJzdXl+g4eKjY2MioaCfXh1cnJydXh9goaKjI2NioeDfnl1c3JydHh8gYWJjI2N\r\ni4iDf3p2c3JydHd7gIWJi42Ni4iEf3t3dHJydHZ6f4SIi42NjImFgHx4dHJyc3Z6foOHio2NjImG\r\ngX14dXNyc3V5fYKGioyNjIqGgn15dXNyc3V4fYGGiYyNjIqHg356dnNyc3R4fICFiYuNjYuIhH97\r\nd3RycnR3e4CEiIuNjYuIhIB7d3RzcnR2en+Dh4qMjYuJhYF8eHVzcnN2eX6Ch4qMjYyJhoJ9eXVz\r\ncnN1eX2ChomMjYyKh4J+enZzcnN1eHyBhYmLjYyKh4N/end0c3N0eHuAhIiLjIyLiIR/e3d0c3N0\r\nd3t/hIeKjIyLiIWAfHh1c3N0dnp+g4eKjIyLiYWBfXl1c3N0dnl9goaJjIyMiYaCfXl2dHNzdXl9\r\ngYWJi4yMioeDfnp2dHNzdXh8gIWIi4yMioeDf3t3dHNzdXd7gISIioyMi4iEgHx4dXNzdHd6f4OH\r\nioyMi4iFgXx4dXNzdHZ6foKGiYuMi4mGgX15dnRzdHZ5fYGGiYuMi4mGgn56dnRzdHV5fIGFiIuM\r\njIqHg397d3Rzc3V4fICEiIqMjIqHhH97eHVzc3V3e3+Dh4qLjIqIhIB8eHV0c3R3en6DhomLjIuI\r\nhYF9eXZ0c3R2en6ChomLjIuJhoJ+enZ0c3R2eX2BhYiLjIuJhoN+end1c3R2eHyAhIiKi4uKh4N/\r\ne3h1dHR1eHuAhIeKi4uKh4SAfHh1dHR1d3t/g4eJi4uKiIWBfXl2dHR1d3p+goaJi4uLiIWBfXl2\r\ndHR0dnl9gYWIiouLiYaCfnp3dXR0dnl9gYWIiouLiYaDf3t3dXR0dnh8gISHiouLioeDf3x4dXR0\r\ndXh7f4OHiYuLioeEgHx5dnR0dXd7foKGiYuLioiFgX15dnV0dXd6foKFiIqLioiFgn56d3V0dXZ5\r\nfYGFiIqLiomGgn57d3V0dHZ5fICEh4qLi4mGg397eHZ0dHZ4fICDh4mLi4mHhIB8eXZ0dHV4e3+D\r\nhomKi4qHhIF9eXZ1dHV3en6ChoiKi4qIhYF9end1dHV3en2BhYiKi4qIhYJ+end1dHV3eX2BhIeK\r\ni4qJhoN/e3h2dXV2eXyAhIeJioqJh4N/fHh2dXV2eHt/g4aJioqJh4SAfHl2dXV2eHt+goaIioqJ\r\nh4SBfXp3dXV1d3p+goWIioqKiIWCfnp3dXV1d3p9gYSHiYqKiIaCfnt4dnV1d3l9gISHiYqKiYaD\r\nf3x4dnV1dnl8gIOGiYqKiYeDgHx5d3V1dnh7f4KGiIqKiYeEgH16d3V1dnh7foKFiIqKiYeFgX56\r\nd3Z1dnd6foGFh4mKiYiFgn57eHZ1dXd6fYCEh4mKioiGgn97eHZ1dXd5fICDhomKioiGg398eXd1\r\ndXZ5fH+DhoiKiomHhIB9eXd2dXZ4e3+ChYiJiomHhIF9end2dXZ4e36BhYeJiomHhYF+e3h2dXZ3\r\nen2BhIeJiomIhYJ/e3h2dXZ3en2Ag4aIiYmIhoN/fHl3dnZ3eXyAg4aIiYmIhoOAfHl3dnZ3eXx/\r\ngoWIiYmIh4SAfXp3dnZ2eHt+goWHiYmJh4SBfnp4dnZ2eHp+gYSHiYmJh4WCfnt4d3Z2eHp9gISG\r\niImJiIWCf3x5d3Z2d3p9gIOGiImJiIaDf3x5d3Z2d3l8f4KFiImJiIaDgH16eHZ2d3l7f4KFh4mJ\r\niIaEgX16eHZ2d3h7foGEh4iJiIeEgX57eHd2dnh6fYGEhoiJiYeFgn97eXd2dnh6fYCDhoiJiYeF\r\ngn98eXd2dnd6fICDhYiJiYiGg4B9enh2dnd5fH+ChYeIiYiGg4B9enh3dnd5e36ChIeIiYiGhIF+\r\ne3h3dnd4e36BhIaIiYiHhIF+e3l3dnd4en2Ag4aIiYiHhYJ/fHl3d3d4en2Ag4WHiIiHhYOAfHp4\r\nd3d4enx/goWHiIiHhoOAfXp4d3d3eXx/goWHiIiIhoSBfnt4d3d3eXt+gYSGiIiIhoSBfnt5d3d3\r\neXt+gYOGiIiIh4SCf3x5eHd3eHp9gIOFh4iIh4WCf3x6eHd3eHp9f4KFh4iIh4WDgH16eHd3eHp8\r\nf4KFh4iIh4aDgH17eXd3eHl8foGEhoiIh4aEgX57eXd3eHl7foGEhoeIiIaEgX58eXh3d3l7fYCD\r\nhYeIiIaEgn98enh3d3h6fYCDhYeIiIeFgoB9enh3d3h6fH+ChYeIiIeFg4B9e3l3d3h6fH+ChIaH\r\niIeFg4F+e3l4d3h5fH6BhIaHiIeGhIF+fHl4d3h5e36Bg4WHiIeGhIJ/fHp4d3h5e32Ag4WHh4eG\r\nhIJ/fXp4eHh5en1/goWGh4eGhYKAfXt5eHh4enx/goSGh4eHhYOAfnt5eHh4enx/gYSGh4eHhYOB\r\nfnx5eHh4eXx+gYOFh4eHhoSBf3x6eHh4eXt+gIOFh4eHhoSCf3x6eXh4eXt9gIKFhoeHhoSCgH17\r\neXh4eXp9f4KEhoeHhoWDgH17eXh4eXp8f4GEhoeHhoWDgH57enh4eXp8foGDhYeHh4WDgX58enl4\r\neHp8foCDhYaHh4aEgX98enl4eHl7fYCChYaHh4aEgn99e3l4eHl7fX+ChIaHh4aEgoB9e3l4eHl7\r\nfX+ChIaHh4aFg4B+e3p5eHl6fH+Bg4WGh4aFg4F+fHp5eHl6fH6Bg4WGh4aFg4F/fHp5eHl6fH6A\r\ng4WGh4aFhIF/fXt5eXl6e32AgoSGhoaGhIKAfXt5eXl5e31/goSFhoaGhIKAfnt6eXl5e31/gYOF\r\nhoaGhYOAfnx6eXl5enx+gYOFhoaGhYOBfnx6eXl5enx+gIOEhoaGhYOBf317eXl5enx+gIKEhYaG\r\nhYSCf317enl5ent9gIKEhYaGhYSCgH17enl5ent9f4GDhYaGhYSCgH58enl5eXt9f4GDhYaGhoSD\r\ngX58enl5eXp8foGDhIaGhoWDgX99e3p5eXp8foCChIWGhoWDgX99e3p5eXp8foCChIWGhoWEgn99\r\ne3p5eXp7fX+Bg4WGhoWEgoB+fHp5eXp7fX+Bg4WFhoWEgoB+fHt6eXp7fX+Bg4SFhoWEg4F/fXt6\r\neXp7fH6AgoSFhoWEg4F/fXt6eXp6fH6AgoSFhYWFg4F/fXx6enp6fH1/goOFhYWFg4KAfnx6enp6\r\ne31/gYOEhYWFhIKAfnx7enp6e31/gYOEhYWFhIKAfn17enp6e31+gIKEhYWFhIOBf317enp6e3x+\r\ngIKEhYWFhIOBf318enp6e3x+gIKDhIWFhIOBgH58e3p6e3x9f4GDhIWFhYOCgH58e3p6enx9f4GD\r\nhIWFhYSCgH59e3p6ent9f4GChIWFhYSCgX99e3p6ent9foCCg4SFhYSDgX99fHt6ent8foCCg4SF\r\nhYSDgX9+fHt6ent8fn+Bg4SFhYSDgYB+fHt6ent8fX+Bg4SFhYSDgoB+fXt6ent8fX+BgoSEhYSD\r\ngoB/fXx7ent8fX+AgoOEhYSEgoF/fXx7ent7fX6AgoOEhYSEgoF/fXx7ent7fH6AgYOEhISEg4GA\r\nfnx7e3t7fH5/gYOEhISEg4GAfn17e3t7fH1/gYKDhISEg4KAfn18e3t7fH1/gIKDhISEg4KAf318\r\ne3t7fH1+gIKDhISEg4KBf318e3t7fH1+gIGDhISEg4KBf358e3t7e31+f4GChISEhIOBgH59fHt7\r\ne3x+f4GCg4SEhIOBgH59fHt7e3x9f4CCg4SEhIOCgH99fHt7e3x9f4CCg4SEhIOCgH99fHt7e3x9\r\nfoCBg4OEhIOCgX9+fHx7e3x9foCBgoOEhIOCgYB+fXx7e3x9fn+BgoOEhIOCgYB+fXx7e3x8fn+B\r\ngoOEhIODgYB/fXx8e3x8fX+AgoODhIODgoB/fnx8e3x8fX+AgYKDhIODgoF/fn18e3x8fX6AgYKD\r\nhIODgoF/fn18fHx8fX5/gYKDg4ODgoGAfn18fHx8fX5/gYKDg4ODgoGAf318fHx8fX5/gIKDg4OD\r\ngoGAf359fHx8fX5/gIGCg4ODgoKAf359fHx8fH1/gIGCg4ODg4KBf359fHx8fH1+gIGCg4ODg4KB\r\nf359fHx8fH1+f4GCg4ODg4KBgH59fXx8fH1+f4CCgoODg4KBgH9+fXx8fH1+f4CBgoODg4KBgH9+\r\nfXx8fH1+f4CBgoODg4KBgH9+fXx8fH1+f4CBgoODg4KCgX9+fX18fH19foCBgoKDg4KCgYB+fX18\r\nfH19fn+AgYKDg4KCgYB/fn18fH19fn+AgYKDg4KCgYB/fn19fH19fn+AgYKCg4KCgYB/fn19fH19\r\nfn+AgYKCg4KCgYB/fn19fH19fn+AgYGCgoKCgYF/fn59fX19fn5/gIGCgoKCgoGAf359fX19fX5/\r\ngIGCgoKCgoGAf359fX19fX5/gIGCgoKCgoGAf359fX19fX5/gIGCgoKCgoGAf35+fX19fX5/gIGB\r\ngoKCgoGAf39+fX19fX5/gICBgoKCgoGAgH9+fX19fX5+f4CBgoKCgoGBgH9+fX19fX5+f4CBgoKC\r\ngoGBgH9+fn19fX5+f4CBgYKCgoGBgH9+fn19fX5+f4CBgYKCgoGBgH9/fn19fX1+f4CAgYKCgoKB\r\ngIB/fn59fX1+f3+AgYGCgoKBgIB/fn59fX1+f3+AgYGCgoKBgYB/fn59fX1+fn+AgYGCgoKBgYB/\r\nfn5+fX1+fn+AgIGBgoKBgYB/f35+fX1+fn+AgIGBgoGBgYB/f35+fn5+fn9/gIGBgYGBgYCAf35+\r\nfn5+fn9/gIGBgYGBgYCAf35+fn5+fn9/gIGBgYGBgYCAf39+fn5+fn9/gICBgYGBgYCAf39+fn5+\r\nfn9/gICBgYGBgYGAf39+fn5+fn5/gICBgYGBgYGAgH9+fn5+fn5/f4CAgYGBgYGAgH9/fn5+fn5/\r\nf4CAgYGBgYGAgH9/fn5+fn5/f4CAgYGBgYGAgH9/fn5+fn5/f4CAgYGBgYGAgH9/fn5+fn5/f4CA\r\ngIGBgYGAgH9/f35+fn5/f3+AgIGBgYGAgIB/f35+fn5/f3+AgIGBgYGAgIB/f39+fn5/f3+AgICB\r\ngYGAgIB/f39+fn5/f3+AgICBgYGAgIB/f39+fn5/f3+AgICAgYGAgIB/f39/fn5/f3+AgICAgYCA\r\ngICAf39/f39/f39/gICAgICAgICAf39/f39/f39/gICAgICAgICAf39/f39/f39/gICAgICAgICA\r\nf39/f39/f39/gICAgICAgICAf39/f39/f39/gICAgICAgICAf39/f39/f39/gICAgICAgICAgH9/\r\nf39/f39/f4CAgICAgICAgH9/f39/f39/f4CAgICAgICAgH9/f39/f39/f4CAgICAgICAgH9/f39/\r\nf39/f4CAgICAgICAgH9/f39/f39/f4CAgICAgICAgH9/f39/f39/f3+AgICAgICAgIB/f39/f39/\r\nf3+AgICAgICAgIB/f39/f39/f3+AgICAgICAgIB/f39/f39/f3+AgICAgICAgIB/f39/f39/f3+A\r\ngICAgICAgIB/f39/f39/f38=";

/// A mail with a sound attached, which the reading pane plays with the player of the notes (MAIL-240, #593).
fn eml_voice_note() -> Vec<u8> {
    let head =
        "From: Hans Müller <hans@example.com>\r\nTo: Ada Example <ada@example.com>\r\nSubject: Voice note: walkthrough of hall B\r\nDate: 06 Nov 2026 09:18:00 +0100\r\nMessage-ID: <demo-voice-note@example.com>\r\nMIME-Version: 1.0\r\n";
    format!("{head}Content-Type: multipart/mixed; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHello Ada,\r\n\r\nI walked through hall B and left you a short voice note about the stage and the cables.\r\n\r\nHans\r\n--b1\r\nContent-Type: audio/wav; name=\"hall-b-walkthrough.wav\"\r\nContent-Disposition: attachment; filename=\"hall-b-walkthrough.wav\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{VOICE_NOTE_WAV_BASE64}\r\n--b1--\r\n").into_bytes()
}

/// Put two mails into the outbox of the demo account through the real transitions: one the server refused (Failed) and one
/// whose answer never came (Unsure), so the Outbox detail can be pictured in both states (MAIL-227, #138).
fn seed_outbox(root: &Path) -> Result<(), String> {
    let ob = Outbox::new(root);
    let now = 1_794_000_000 + 13 * 86_400;
    let date = "2026-11-13";
    let mails = [
        (
            "Hans Müller <hans@example.com>",
            "Re: Lecture hall B: projector and floor plan",
            "Hello Hans,\n\nthe seating in the floor plan is fine for us. Please confirm the room for Thursday.\n\nAda",
            Outcome::Failed("550 5.1.1 <hans@example.com>: Recipient address rejected: User unknown".into()),
        ),
        ("Dora Berg <dora@example.com>", "Re: Lunch on Friday?", "Noon is good, see you at the pizza place.\n\nAda", Outcome::Unsure("Connection reset by peer while waiting for the reply to DATA".into())),
    ];
    // a minute apart, so the list (oldest first) has the same order in every picture
    for (i, (to, subject, body, outcome)) in mails.into_iter().enumerate() {
        let now = now + 60 * i as i64;
        let mut d = new_draft(ACCOUNT, "Ada Example", "ada@example.com", "");
        d.to = to.into();
        d.subject = subject.into();
        d.body = body.into();
        let built = build(&d, &BuildOptions { now, ..BuildOptions::default() }).map_err(|e| e.0)?;
        ob.queue(&d, &built, now, now, date)?;
        ob.begin_send(ACCOUNT, &d.id, now)?;
        ob.finish(ACCOUNT, &d.id, outcome, now)?;
    }
    Ok(())
}

/// Fill the store at `root` with a few mails in an Inbox and a Sent folder, and two mails in the outbox.
pub fn seed(root: &Path) -> Result<(), String> {
    let store = MailStore::open(root).map_err(|e| e.0)?;
    let mails: &[(&str, &str, u32, &str, bool, bool)] = &[
        (
            "Hans Müller <hans@example.com>",
            "Lecture hall B: projector and floor plan",
            13,
            "Hello Ada,\r\n\r\nthe projector in hall B is booked for Thursday. The floor plan is attached; please check the seating before we confirm the room.\r\n\r\nBest,\r\nHans",
            true,
            false,
        ),
        ("Dora Berg <dora@example.com>", "Lunch on Friday?", 13, "Pizza at noon?\r\n\r\nDora", false, false),
        ("Bob Stone <bob@example.com>", "Invoice 2026-114", 12, "Please find the invoice for the lecture hall rental below. Payment is due within 30 days.\r\n\r\nBob", false, true),
        ("Carol Weber <carol@example.com>", "Re: Schedule for the autumn workshop", 11, "Thursday works for me. Shall we meet at 10:00 in room 2.14?\r\n\r\nCarol", false, true),
        ("Notes Newsletter <news@example.com>", "Your weekly digest", 10, "Five things that happened in notes this week.", false, true),
        ("Erik Ahlberg <erik@example.com>", "Budget questions", 9, "Could you send me the updated budget sheet before Monday?\r\n\r\nErik", false, true),
        ("Fatima Noor <fatima@example.com>", "Welcome to the project", 7, "Welcome aboard! The kick-off notes are in the shared folder.\r\n\r\nFatima", false, true),
        ("Gregor Lang <gregor@example.com>", "Parking permit", 5, "Your parking permit for November is ready at the front desk.", false, true),
    ];
    let inbox = store.ensure_folder(ACCOUNT, "Demo mail", "INBOX", Some("/"), None, true).map_err(|e| e.0)?;
    let sent = store.ensure_folder(ACCOUNT, "Demo mail", "Sent", Some("/"), Some("\\Sent"), true).map_err(|e| e.0)?;
    store.ensure_folder(ACCOUNT, "Demo mail", "Trash", Some("/"), Some("\\Trash"), false).map_err(|e| e.0)?;
    store.ensure_folder(ACCOUNT, "Demo mail", "Projects/Hall B", Some("/"), None, true).map_err(|e| e.0)?;
    let fill = |folder: &FolderRow, items: Vec<(Vec<u8>, bool, i64)>| -> Result<(), String> {
        let f = FolderRow { uidvalidity: Some(1), ..folder.clone() };
        let mut ops = vec![Op::FolderState { folder: f.id, uidvalidity: Some(1), uidnext: Some(items.len() as u32 + 1), highestmodseq: None, last_sync: 1 }];
        for (i, (raw, seen, date)) in items.iter().enumerate() {
            let m = store.save_message(&f, 1, i as u32 + 1, raw, if *seen { "\\Seen" } else { "" }, Some(*date)).map_err(|e| e.0)?;
            ops.push(Op::message(m));
        }
        store.commit(ops).map_err(|e| e.0)
    };
    // oldest first, so the newest has the highest UID
    let mut inbox_items: Vec<(Vec<u8>, bool, i64)> = mails.iter().rev().map(|(from, subject, day, body, att, seen)| (eml(from, subject, *day, body, *att), *seen, 1_794_000_000 + i64::from(*day) * 86_400)).collect();
    inbox_items.push((eml_voice_note(), true, 1_794_000_000 + 6 * 86_400));
    inbox_items.sort_by_key(|x| x.2);
    fill(&inbox, inbox_items)?;
    fill(&sent, vec![(eml("Ada Example <ada@example.com>", "Re: Schedule for the autumn workshop", 11, "Thursday is fine, see you there.\r\n\r\nAda", false), true, 1_794_000_000 + 11 * 86_400)])?;
    seed_outbox(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mail::outbox::State;

    // spec: MAIL-050
    #[test]
    fn the_demo_store_has_mail_in_its_folders() {
        let root = test_dir::TestDir::new("mail-demo");
        seed(&root).unwrap();
        let store = MailStore::open(&root).unwrap();
        let r = store.reader().unwrap();
        let folders = r.folders(Some(ACCOUNT)).unwrap();
        let inbox = folders.iter().find(|f| f.name == "INBOX").unwrap();
        let list = r.list(inbox.id, 50, 0).unwrap();
        assert_eq!(list.len(), 9);
        assert!(list[0].subject.starts_with("Lecture hall B") || list[0].subject.starts_with("Lunch"), "{:?}", list[0].subject);
        assert!(list.iter().any(|m| m.has_attachments));
    }

    // spec: MAIL-240
    #[test]
    fn the_demo_inbox_has_a_mail_with_a_sound_the_reading_pane_can_play() {
        let root = test_dir::TestDir::new("mail-demo-sound");
        seed(&root).unwrap();
        let store = MailStore::open(&root).unwrap();
        let r = store.reader().unwrap();
        let inbox = r.folders(Some(ACCOUNT)).unwrap().into_iter().find(|f| f.name == "INBOX").unwrap();
        let m = r.list(inbox.id, 50, 0).unwrap().into_iter().find(|m| m.subject.starts_with("Voice note")).expect("the voice note is there");
        let raw = store.read_raw(&m).unwrap();
        let parsed = crate::mail::parse(&raw);
        let sound = parsed.attachments.iter().find(|a| a.name == "hall-b-walkthrough.wav").expect("the sound is attached");
        assert!(crate::media::attachment_audio_ext(&sound.name, &sound.mime).is_some(), "the reading pane gives it a player");
        assert!(sound.data.starts_with(b"RIFF") && sound.data.len() > 10_000, "a real WAV file");
    }

    // spec: MAIL-227
    #[test]
    fn the_demo_outbox_has_one_failed_and_one_unsure_mail() {
        let root = test_dir::TestDir::new("mail-demo-outbox");
        seed(&root).unwrap();
        let items = Outbox::new(&root).list(Some(ACCOUNT));
        let states: Vec<_> = items.iter().map(|i| i.state).collect();
        assert_eq!(items.len(), 2, "{states:?}");
        assert_eq!(states.iter().filter(|s| **s == State::Failed).count(), 1, "{states:?}");
        assert_eq!(states.iter().filter(|s| **s == State::Unsure).count(), 1, "{states:?}");
        assert!(items.iter().all(|i| i.error.is_some()), "both say why");
        assert_eq!(states, [State::Failed, State::Unsure], "the same order in every run");
    }
}
